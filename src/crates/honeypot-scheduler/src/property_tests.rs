//! Randomized invariant checks over seeded operation sequences.

use std::time::{Duration, Instant};

use honeypot_core::{HarnessKind, ProjectId};

use super::{AgentRequest, QueueReason, QuotaKey, Scheduler, SchedulerLimits, WaitReason};

/// Small deterministic LCG (Knuth MMIX constants).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> Option<T> {
        (!items.is_empty()).then(|| items[self.below(items.len())].clone())
    }
}

const PROJECTS: [&str; 3] = ["alpha", "beta", "gamma"];

fn quotas() -> [QuotaKey; 3] {
    [
        QuotaKey::harness(HarnessKind::Claude),
        QuotaKey::account(HarnessKind::Claude, "work"),
        QuotaKey::harness(HarnessKind::Codex),
    ]
}

fn random_limits(rng: &mut Lcg) -> SchedulerLimits {
    let mut limits = SchedulerLimits::default();
    if rng.below(4) > 0 {
        limits.total = Some(rng.below(5));
    }
    for quota in quotas() {
        if rng.below(3) > 0 {
            limits.per_quota.insert(quota, rng.below(4));
        }
    }
    if rng.below(2) == 0 {
        limits.default_per_project = Some(1 + rng.below(3));
    }
    for project in PROJECTS {
        if rng.below(3) == 0 {
            limits
                .per_project
                .insert(ProjectId::from(project), rng.below(4));
        }
    }
    limits
}

/// Checks that every run granted by the last `schedule` fits all limits as they
/// are now, and that nothing admissible was left waiting.
fn check_after_schedule(s: &Scheduler, granted: &[super::AgentRunId]) {
    let limits = s.limits();
    for id in granted {
        let request = s.request(*id).expect("granted run exists");
        assert!(!s.is_paused(&request.quota), "granted on a paused quota");
        if let Some(limit) = limits.total {
            assert!(s.running_total() <= limit, "total limit exceeded");
        }
        if let Some(limit) = limits.quota_limit(&request.quota) {
            assert!(
                s.running_for_quota(&request.quota) <= limit,
                "harness limit exceeded"
            );
        }
        if let Some(limit) = limits.project_limit(&request.project) {
            assert!(
                s.running_for_project(&request.project) <= limit,
                "project limit exceeded"
            );
        }
    }
    for queued in s.queued() {
        assert_ne!(
            queued.reason,
            QueueReason::Ready,
            "an admissible request was left waiting"
        );
    }
}

fn run_sequence(seed: u64) {
    let mut rng = Lcg(seed);
    let t0 = Instant::now();
    let mut s = Scheduler::new(random_limits(&mut rng));
    let quotas = quotas();

    for step in 0..400u64 {
        let now = t0 + Duration::from_secs(step);
        match rng.below(10) {
            0..=3 => {
                let project = PROJECTS[rng.below(PROJECTS.len())];
                let quota = quotas[rng.below(quotas.len())].clone();
                let priority = rng.below(3) as i32 - 1;
                s.submit(
                    AgentRequest::new(project, quota).with_priority(priority),
                    now,
                );
            }
            4 => {
                let all: Vec<_> = s
                    .running()
                    .into_iter()
                    .chain(s.yielded())
                    .chain(s.queued().into_iter().map(|q| q.id))
                    .collect();
                if let Some(id) = rng.pick(&all) {
                    s.release(id).expect("known run");
                }
            }
            5 => {
                if let Some(id) = rng.pick(&s.running()) {
                    let reason = [WaitReason::SubAgents, WaitReason::Human][rng.below(2)];
                    s.yield_slot(id, reason, now).expect("running");
                }
            }
            6 => {
                if let Some(id) = rng.pick(&s.yielded()) {
                    s.resume(id, now).expect("yielded");
                }
            }
            7 => {
                let quota = quotas[rng.below(quotas.len())].clone();
                if rng.below(2) == 0 {
                    s.pause_quota(quota);
                } else {
                    s.restore_quota(&quota);
                }
            }
            8 => {
                let limits = random_limits(&mut rng);
                s.set_limits(limits);
            }
            _ => {
                if let Some(id) = rng.pick(&s.running()) {
                    s.release(id).expect("running");
                }
            }
        }
        let granted = s.schedule(now);
        check_after_schedule(&s, &granted);
    }

    // Drain: with usable limits and no paused quota, everything must
    // eventually run (no starvation, no deadlock).
    let end = t0 + Duration::from_secs(1_000);
    for quota in &quotas {
        s.restore_quota(quota);
    }
    s.set_limits(
        SchedulerLimits::default()
            .with_total(2)
            .with_default_per_project(1),
    );
    for id in s.yielded() {
        s.resume(id, end).expect("yielded");
    }
    let mut rounds = 0;
    loop {
        let granted = s.schedule(end);
        check_after_schedule(&s, &granted);
        let running = s.running();
        if running.is_empty() {
            break;
        }
        for id in running {
            s.release(id).expect("running");
        }
        rounds += 1;
        assert!(rounds <= 500, "queue does not drain (seed {seed})");
    }
    assert!(s.queued().is_empty(), "starved requests (seed {seed})");
}

#[test]
fn random_sequences_keep_invariants() {
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(8);
    let total = 200u64;
    let step = total.div_ceil(workers as u64);
    std::thread::scope(|s| {
        for chunk in 0..workers as u64 {
            let start = chunk * step;
            let end = (start + step).min(total);
            s.spawn(move || {
                for seed in start..end {
                    run_sequence(seed);
                }
            });
        }
    });
}

/// Under a single slot and constant pressure, every project with waiting work
/// gets a grant at least once per round-robin cycle, whatever the priorities
/// of the other projects.
#[test]
fn bounded_wait_across_projects() {
    let mut rng = Lcg(42);
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_total(1));
    let quota = QuotaKey::harness(HarnessKind::Claude);
    // Round since which each project has been waiting without a grant.
    let mut waiting_from: [Option<usize>; PROJECTS.len()] = [None; PROJECTS.len()];

    for round in 0..300 {
        for _ in 0..rng.below(3) {
            let project = PROJECTS[rng.below(PROJECTS.len())];
            let priority = rng.below(5) as i32;
            s.submit(
                AgentRequest::new(project, quota.clone()).with_priority(priority),
                t,
            );
        }
        let granted = s.schedule(t);
        assert!(granted.len() <= 1);
        let served = granted
            .first()
            .map(|id| s.request(*id).expect("granted").project.clone());
        for id in granted {
            s.release(id).expect("running");
        }
        let queued = s.queued();
        for (i, project) in PROJECTS.iter().enumerate() {
            let project = ProjectId::from(*project);
            let has_work = queued.iter().any(|q| q.request.project == project);
            if served.as_ref() == Some(&project) || !has_work {
                waiting_from[i] = has_work.then_some(round);
            } else if waiting_from[i].is_none() {
                waiting_from[i] = Some(round);
            }
            if let Some(since) = waiting_from[i] {
                assert!(
                    round - since < PROJECTS.len(),
                    "project {project} skipped for a full cycle"
                );
            }
        }
    }
}
