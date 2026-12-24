//! The sign-in of the demo. It never opens a browser: it asks for a code, and any code will do.

use super::{MockClient, State};
use crate::*;

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: code.into(),
    }
}

/// `claude` of `claude/work`.
fn harness_of(quota: &str) -> &str {
    quota.split('/').next().unwrap_or_default()
}

impl State {
    fn flow(&self, quota: &str) -> SignInFlow {
        let flows = &self.accounts.sign_ins;
        flows.get(quota).cloned().unwrap_or_default()
    }

    fn signs_in(&mut self, quota: &str, flow: SignInFlow) {
        if flow.state == SignInState::Succeeded {
            self.accounts.signed_out.retain(|q| q != quota);
        }
        self.accounts.sign_ins.insert(quota.to_owned(), flow);
        self.changed();
    }
}

impl SignInClient for MockClient {
    fn sign_in(&self, quota: &str) -> ClientResult<SignInStatus> {
        if !matches!(harness_of(quota), "claude" | "codex") {
            return Err(refused("sign_in_unsupported"));
        }
        let s = self.lock();
        s.known(quota)?;
        let signed_in = !s.accounts.signed_out.iter().any(|q| q == quota);
        Ok(SignInStatus {
            signed_in: Some(signed_in),
            can_sign_in: true,
            // The agents of the demo work under the account of the machine.
            waiting_agents: if signed_in || quota != "claude" { 0 } else { 2 },
            flow: s.flow(quota),
            ..SignInStatus::default()
        })
    }

    fn start_sign_in(&self, quota: &str) -> ClientResult<SignInStatus> {
        self.sign_in(quota)?;
        let mut s = self.lock();
        let running = s.accounts.sign_ins.iter().any(|(other, flow)| {
            harness_of(other) == harness_of(quota) && flow.state == SignInState::Running
        });
        if running {
            return Err(refused("sign_in_running"));
        }
        if !s.accounts.signed_out.iter().any(|q| q == quota) {
            s.accounts.signed_out.push(quota.to_owned());
        }
        s.signs_in(
            quota,
            SignInFlow {
                state: SignInState::Running,
                url: Some("https://example.com/sign-in".into()),
                needs_code: true,
            },
        );
        drop(s);
        self.sign_in(quota)
    }

    fn submit_sign_in_code(&self, quota: &str, code: &str) -> ClientResult<()> {
        if self.sign_in(quota)?.flow.state != SignInState::Running {
            return Err(refused("no_sign_in"));
        }
        if code.trim().is_empty() {
            return Err(refused("invalid_code"));
        }
        self.end_sign_in(quota, SignInState::Succeeded);
        Ok(())
    }

    fn cancel_sign_in(&self, quota: &str) -> ClientResult<()> {
        if self.sign_in(quota)?.flow.state == SignInState::Running {
            self.end_sign_in(quota, SignInState::Cancelled);
        }
        Ok(())
    }
}

impl MockClient {
    fn end_sign_in(&self, quota: &str, state: SignInState) {
        let flow = SignInFlow {
            state,
            ..SignInFlow::default()
        };
        self.lock().signs_in(quota, flow);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code<T: std::fmt::Debug>(result: ClientResult<T>) -> String {
        match result {
            Err(ClientError::Api { code, .. }) => code,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_demo_signs_in_with_any_code() {
        let client = MockClient::new();
        client.start_sign_in("claude").unwrap();
        assert_eq!(client.sign_in("claude").unwrap().signed_in, Some(false));
        assert_eq!(code(client.start_sign_in("claude/pro")), "sign_in_running");
        client.submit_sign_in_code("claude", "abc").unwrap();
        let status = client.sign_in("claude").unwrap();
        assert_eq!(status.flow.state, SignInState::Succeeded);
        assert_eq!(status.signed_in, Some(true));
        assert_eq!(code(client.sign_in("antigravity")), "sign_in_unsupported");
        assert_eq!(code(client.sign_in("claude/nobody")), "unknown_account");
    }
}
