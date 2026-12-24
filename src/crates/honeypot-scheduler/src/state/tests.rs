use super::*;

fn claude() -> QuotaKey {
    QuotaKey::harness(HarnessKind::Claude)
}

fn codex() -> QuotaKey {
    QuotaKey::harness(HarnessKind::Codex)
}

fn req(project: &str, quota: QuotaKey) -> AgentRequest {
    AgentRequest::new(project, quota)
}

fn reason_of(s: &Scheduler, id: AgentRunId) -> QueueReason {
    s.queued()
        .into_iter()
        .find(|q| q.id == id)
        .map(|q| q.reason)
        .expect("request is queued")
}

#[test]
fn a_task_keeps_its_own_limit() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_per_task(1));
    let (one, two) = (TaskId::new(), TaskId::new());
    let first = s.submit(req("a", claude()).with_task(one.clone()), t);
    let second = s.submit(req("a", claude()).with_task(one), t);
    let other = s.submit(req("a", claude()).with_task(two), t);
    let free = s.submit(req("a", claude()), t);
    assert_eq!(s.schedule(t), vec![first, other, free]);
    assert_eq!(reason_of(&s, second), QueueReason::TaskLimit { limit: 1 });
    // A waiting agent leaves its place.
    s.yield_slot(first, WaitReason::SubAgents, t).unwrap();
    assert_eq!(s.schedule(t), vec![second]);
}

#[test]
fn an_agent_in_the_middle_of_its_turn_follows_its_run_to_another_account() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default());
    let work = QuotaKey::account(HarnessKind::Claude, "work");
    let (one, two) = (ExecutionId::new(), ExecutionId::new());
    let moved = s.submit(req("a", claude()).with_execution(one.clone()), t);
    let other = s.submit(req("a", claude()).with_execution(two), t);
    s.submit(req("a", claude()).with_execution(one.clone()), t);
    s.schedule(t);
    s.yield_slot(moved, WaitReason::SubAgents, t).unwrap();
    s.yield_slot(other, WaitReason::SubAgents, t).unwrap();
    s.pause_quota(claude());
    s.move_quota(&one, &claude(), &work);
    s.resume(moved, t).unwrap();
    s.resume(other, t).unwrap();
    assert_eq!(s.schedule(t), vec![moved]);
    let running = |quota: &QuotaKey| {
        let usage = s.quota_usage();
        usage.iter().find(|u| u.quota == *quota).unwrap().running
    };
    assert_eq!((running(&work), running(&claude())), (1, 1));
}

#[test]
fn quota_usage_counts_each_harness() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_quota(claude(), 1));
    assert_eq!(
        s.quota_usage(),
        vec![QuotaUsage {
            quota: claude(),
            running: 0,
            waiting: 0,
            queued: 0,
            limit: Some(1),
            paused: false,
        }]
    );
    let first = s.submit(req("a", claude()), t);
    s.submit(req("a", claude()), t);
    let other = s.submit(req("a", codex()), t);
    s.schedule(t);
    s.yield_slot(other, WaitReason::Human, t).unwrap();
    s.pause_quota(codex());
    let usage = s.quota_usage();
    assert_eq!(usage.len(), 2);
    let claude_use = &usage[0];
    assert_eq!(claude_use.quota, claude());
    assert_eq!((claude_use.running, claude_use.queued), (1, 1));
    let codex_use = &usage[1];
    assert_eq!((codex_use.waiting, codex_use.limit), (1, None));
    assert!(codex_use.paused);
    s.release(first).unwrap();
    assert_eq!(s.quota_usage()[0].running, 0);
}

#[test]
fn background_requests_go_after_every_waiting_foreground_one() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_quota(claude(), 1));
    let running = s.submit(req("a", claude()), t);
    assert_eq!(s.schedule(t), vec![running]);
    // The concierge asks first, a coding agent after it: the coding agent goes first.
    let concierge = s.submit(req("@concierge", claude()).with_background(), t);
    let coder = s.submit(req("b", claude()).with_priority(-10), t);
    assert!(s.schedule(t).is_empty());
    s.release(running).unwrap();
    assert_eq!(s.schedule(t), vec![coder]);
    s.release(coder).unwrap();
    assert_eq!(s.schedule(t), vec![concierge]);
}

#[test]
fn background_requests_use_free_slots_nobody_waits_for() {
    let t = Instant::now();
    // No limit at all: granted at once, even with others queued behind a paused quota.
    let mut s = Scheduler::new(SchedulerLimits::default());
    s.pause_quota(codex());
    s.submit(req("a", codex()), t);
    let concierge = s.submit(req("@concierge", claude()).with_background(), t);
    assert_eq!(s.schedule(t), vec![concierge]);

    // A per-harness limit: a request waiting on another harness does not compete.
    let mut s = Scheduler::new(
        SchedulerLimits::default()
            .with_quota(codex(), 1)
            .with_quota(claude(), 2),
    );
    let busy = s.submit(req("a", codex()), t);
    s.submit(req("a", codex()), t);
    assert_eq!(s.schedule(t), vec![busy]);
    let concierge = s.submit(req("@concierge", claude()).with_background(), t);
    assert_eq!(s.schedule(t), vec![concierge]);

    // A total limit: any waiting request competes.
    let mut s = Scheduler::new(SchedulerLimits::default().with_total(2));
    let a = s.submit(req("a", codex()), t);
    let b = s.submit(req("a", codex()), t);
    let waiting = s.submit(req("a", codex()), t);
    assert_eq!(s.schedule(t), vec![a, b]);
    let concierge = s.submit(req("@concierge", claude()).with_background(), t);
    assert!(s.schedule(t).is_empty());
    s.release(a).unwrap();
    assert_eq!(s.schedule(t), vec![waiting]);
    s.release(b).unwrap();
    assert_eq!(s.schedule(t), vec![concierge]);
}

#[test]
fn total_limit_is_enforced() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_total(2));
    let ids: Vec<_> = (0..3).map(|_| s.submit(req("a", claude()), t)).collect();
    assert_eq!(s.schedule(t), vec![ids[0], ids[1]]);
    assert_eq!(reason_of(&s, ids[2]), QueueReason::TotalLimit { limit: 2 });
    s.release(ids[0]).unwrap();
    assert_eq!(s.schedule(t), vec![ids[2]]);
}

#[test]
fn harness_limit_is_enforced_per_key() {
    let t = Instant::now();
    let work = QuotaKey::account(HarnessKind::Claude, "work");
    let limits = SchedulerLimits::default()
        .with_quota(claude(), 1)
        .with_quota(work.clone(), 1);
    let mut s = Scheduler::new(limits);
    let a = s.submit(req("a", claude()), t);
    let b = s.submit(req("a", claude()), t);
    let c = s.submit(req("a", work.clone()), t);
    let d = s.submit(req("a", codex()), t);
    assert_eq!(s.schedule(t), vec![a, c, d]);
    assert_eq!(reason_of(&s, b), QueueReason::HarnessLimit { limit: 1 });
    assert_eq!(s.running_for_quota(&work), 1);
}

#[test]
fn project_limit_is_enforced() {
    let t = Instant::now();
    let limits = SchedulerLimits::default()
        .with_default_per_project(1)
        .with_project("big", 2);
    let mut s = Scheduler::new(limits);
    let a1 = s.submit(req("a", claude()), t);
    let a2 = s.submit(req("a", claude()), t);
    let b1 = s.submit(req("big", claude()), t);
    let b2 = s.submit(req("big", claude()), t);
    let b3 = s.submit(req("big", claude()), t);
    let granted = s.schedule(t);
    assert_eq!(granted.len(), 3);
    assert!(granted.contains(&a1) && granted.contains(&b1) && granted.contains(&b2));
    assert_eq!(reason_of(&s, a2), QueueReason::ProjectLimit { limit: 1 });
    assert_eq!(reason_of(&s, b3), QueueReason::ProjectLimit { limit: 2 });
}

#[test]
fn grant_requires_both_levels() {
    let t = Instant::now();
    let limits = SchedulerLimits::default()
        .with_total(10)
        .with_quota(claude(), 1)
        .with_project("a", 5);
    let mut s = Scheduler::new(limits);
    s.submit(req("a", claude()), t);
    let blocked = s.submit(req("a", claude()), t);
    s.schedule(t);
    // Project allows it, global harness quota does not.
    assert_eq!(
        reason_of(&s, blocked),
        QueueReason::HarnessLimit { limit: 1 }
    );
    s.set_limits(
        SchedulerLimits::default()
            .with_quota(claude(), 5)
            .with_project("a", 1),
    );
    // Global allows it, project does not.
    assert!(s.schedule(t).is_empty());
    assert_eq!(
        reason_of(&s, blocked),
        QueueReason::ProjectLimit { limit: 1 }
    );
}

#[test]
fn projects_take_turns() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_total(1));
    // Project "a" floods the queue first; "b" and "c" arrive later.
    let a: Vec<_> = (0..5).map(|_| s.submit(req("a", claude()), t)).collect();
    let b: Vec<_> = (0..2).map(|_| s.submit(req("b", claude()), t)).collect();
    let c = s.submit(req("c", claude()), t);
    let mut order = Vec::new();
    for _ in 0..8 {
        let granted = s.schedule(t);
        assert_eq!(granted.len(), 1);
        order.push(granted[0]);
        s.release(granted[0]).unwrap();
    }
    assert_eq!(order, vec![a[0], b[0], c, a[1], b[1], a[2], a[3], a[4]]);
}

#[test]
fn fairness_survives_continuous_arrivals() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_total(1));
    let lonely = s.submit(req("z", claude()), t);
    let mut served_lonely = false;
    for round in 0..4 {
        // "a" keeps adding work, with a higher priority.
        for _ in 0..3 {
            s.submit(req("a", claude()).with_priority(100), t);
        }
        let granted = s.schedule(t);
        if granted == vec![lonely] {
            served_lonely = true;
            assert!(round <= 1, "served within two turns");
            break;
        }
        s.release(granted[0]).unwrap();
    }
    assert!(served_lonely);
}

#[test]
fn priority_then_fifo_within_a_project() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_total(1));
    let low = s.submit(req("a", claude()).with_priority(-1), t);
    let normal1 = s.submit(req("a", claude()), t);
    let high = s.submit(req("a", claude()).with_priority(5), t);
    let normal2 = s.submit(req("a", claude()), t);
    let mut order = Vec::new();
    for _ in 0..4 {
        let granted = s.schedule(t);
        order.push(granted[0]);
        s.release(granted[0]).unwrap();
    }
    assert_eq!(order, vec![high, normal1, normal2, low]);
}

#[test]
fn blocked_harness_does_not_block_other_harness_of_same_project() {
    let t = Instant::now();
    let limits = SchedulerLimits::default().with_quota(claude(), 1);
    let mut s = Scheduler::new(limits);
    let first = s.submit(req("a", claude()), t);
    let urgent = s.submit(req("a", claude()).with_priority(9), t);
    let other = s.submit(req("a", codex()), t);
    // `urgent` outranks `first` but only one claude slot exists.
    assert_eq!(s.schedule(t), vec![urgent, other]);
    assert_eq!(reason_of(&s, first), QueueReason::HarnessLimit { limit: 1 });
}

/// Spec §3: N supervisors waiting on their sub-agents with N slots must not
/// block everything.
#[test]
fn waiting_supervisors_do_not_deadlock_sub_agents() {
    let t = Instant::now();
    let n = 3;
    let mut s = Scheduler::new(SchedulerLimits::default().with_total(n));
    let supervisors: Vec<_> = (0..n)
        .map(|i| s.submit(req(&format!("p{i}"), claude()), t))
        .collect();
    assert_eq!(s.schedule(t).len(), n);

    // Each supervisor spawns two sub-agents: all slots are taken.
    let subs: Vec<_> = supervisors
        .iter()
        .enumerate()
        .flat_map(|(i, _)| {
            let p = format!("p{i}");
            [
                s.submit(req(&p, claude()), t),
                s.submit(req(&p, claude()), t),
            ]
        })
        .collect();
    assert!(s.schedule(t).is_empty());
    assert!(
        s.queued()
            .iter()
            .all(|q| q.reason == QueueReason::TotalLimit { limit: n })
    );

    // Supervisors enter `wait_agent`: they give their slots back.
    for sup in &supervisors {
        s.yield_slot(*sup, WaitReason::SubAgents, t).unwrap();
    }
    let mut done = 0;
    while done < subs.len() {
        let granted = s.schedule(t);
        assert!(!granted.is_empty(), "sub-agents must make progress");
        for id in granted {
            assert!(subs.contains(&id));
            s.release(id).unwrap();
            done += 1;
        }
    }

    // Sub-agents done: supervisors resume and get their slots back.
    for sup in &supervisors {
        s.resume(*sup, t).unwrap();
    }
    assert_eq!(s.schedule(t), supervisors);
}

#[test]
fn resumed_agent_goes_before_fresh_requests() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_total(1));
    let sup = s.submit(req("a", claude()), t);
    s.schedule(t);
    s.yield_slot(sup, WaitReason::Human, t).unwrap();
    // Fresh work from another project takes the free slot meanwhile.
    let fresh1 = s.submit(req("b", claude()).with_priority(100), t);
    let fresh2 = s.submit(req("c", claude()).with_priority(100), t);
    assert_eq!(s.schedule(t), vec![fresh1]);
    // The human answers: the supervisor queues again, ahead of `fresh2`.
    s.resume(sup, t).unwrap();
    let queued = s.queued();
    assert!(queued.iter().any(|q| q.id == sup && q.resumed));
    s.release(fresh1).unwrap();
    assert_eq!(s.schedule(t), vec![sup]);
    s.release(sup).unwrap();
    assert_eq!(s.schedule(t), vec![fresh2]);
}

#[test]
fn resumed_agents_are_served_in_resume_order() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_total(2));
    let a = s.submit(req("a", claude()), t);
    let b = s.submit(req("b", claude()), t);
    s.schedule(t);
    s.yield_slot(a, WaitReason::SubAgents, t).unwrap();
    s.yield_slot(b, WaitReason::SubAgents, t).unwrap();
    let filler1 = s.submit(req("c", claude()), t);
    let filler2 = s.submit(req("c", claude()), t);
    assert_eq!(s.schedule(t).len(), 2);
    s.resume(b, t).unwrap();
    s.resume(a, t).unwrap();
    s.release(filler1).unwrap();
    assert_eq!(s.schedule(t), vec![b]);
    s.release(filler2).unwrap();
    assert_eq!(s.schedule(t), vec![a]);
}

#[test]
fn invalid_transitions_are_rejected() {
    let t = Instant::now();
    let mut s = Scheduler::default();
    let id = s.submit(req("a", claude()), t);
    assert_eq!(
        s.yield_slot(id, WaitReason::Human, t),
        Err(SchedulerError::NotRunning(id))
    );
    assert_eq!(s.resume(id, t), Err(SchedulerError::NotYielded(id)));
    s.release(id).unwrap();
    assert_eq!(s.release(id), Err(SchedulerError::UnknownRun(id)));
}

#[test]
fn quota_pause_and_restore() {
    let t = Instant::now();
    let mut s = Scheduler::default();
    assert!(s.pause_quota(claude()));
    assert!(!s.pause_quota(claude()));
    let blocked = s.submit(req("a", claude()), t);
    let other = s.submit(req("a", codex()), t);
    assert_eq!(s.schedule(t), vec![other]);
    assert_eq!(reason_of(&s, blocked), QueueReason::QuotaPaused);
    assert!(s.restore_quota(&claude()));
    assert!(!s.restore_quota(&claude()));
    assert_eq!(s.schedule(t), vec![blocked]);
}

#[test]
fn pausing_does_not_stop_running_agents() {
    let t = Instant::now();
    let mut s = Scheduler::default();
    let running = s.submit(req("a", claude()), t);
    s.schedule(t);
    s.pause_quota(claude());
    assert_eq!(s.running(), vec![running]);
}

#[test]
fn limits_change_at_runtime() {
    let t = Instant::now();
    let mut s = Scheduler::new(SchedulerLimits::default().with_total(3));
    let ids: Vec<_> = (0..5).map(|_| s.submit(req("a", claude()), t)).collect();
    assert_eq!(s.schedule(t).len(), 3);

    // Lowering: nobody is preempted, but no grant until under the limit.
    s.set_limits(SchedulerLimits::default().with_total(1));
    assert!(s.schedule(t).is_empty());
    assert_eq!(s.running_total(), 3);
    s.release(ids[0]).unwrap();
    s.release(ids[1]).unwrap();
    assert!(s.schedule(t).is_empty());
    s.release(ids[2]).unwrap();
    assert_eq!(s.schedule(t), vec![ids[3]]);

    // Raising: waiting requests start right away.
    s.set_limits(SchedulerLimits::default().with_total(4));
    assert_eq!(s.schedule(t), vec![ids[4]]);
}

#[test]
fn long_human_waits_are_reported() {
    let t = Instant::now();
    let limits = SchedulerLimits::default().with_long_wait_after(Duration::from_secs(900));
    let mut s = Scheduler::new(limits);
    let human = s.submit(req("a", claude()), t);
    let perm = s.submit(req("a", claude()), t);
    let sup = s.submit(req("a", claude()), t);
    s.schedule(t);
    s.yield_slot(human, WaitReason::Human, t).unwrap();
    s.yield_slot(sup, WaitReason::SubAgents, t).unwrap();
    s.yield_slot(perm, WaitReason::Permission, t + Duration::from_secs(600))
        .unwrap();

    assert!(s.long_waits(t + Duration::from_secs(899)).is_empty());
    let later = t + Duration::from_secs(1000);
    let waits = s.long_waits(later);
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0].id, human);
    assert_eq!(waits[0].waited, Duration::from_secs(1000));

    let ids: Vec<_> = s
        .long_waits(t + Duration::from_secs(1500))
        .iter()
        .map(|w| w.id)
        .collect();
    assert_eq!(
        ids,
        vec![human, perm],
        "supervisor waits are not human waits"
    );

    s.resume(human, later).unwrap();
    assert_eq!(s.long_waits(t + Duration::from_secs(1500)).len(), 1);
}

#[test]
fn state_reports_lifecycle() {
    let t = Instant::now();
    let mut s = Scheduler::default();
    let id = s.submit(req("a", claude()), t);
    assert_eq!(
        s.state(id),
        Some(AgentState::Queued {
            since: t,
            resumed: false
        })
    );
    s.schedule(t);
    assert_eq!(s.state(id), Some(AgentState::Running { since: t }));
    s.yield_slot(id, WaitReason::Human, t).unwrap();
    assert_eq!(s.yielded(), vec![id]);
    s.release(id).unwrap();
    assert_eq!(s.state(id), None);
}
