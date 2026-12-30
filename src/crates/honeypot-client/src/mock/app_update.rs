//! The demo has nothing to hold: the app shows its update screens by itself (`--screen update-…`).

use super::MockClient;
use crate::UpdateClient;

impl UpdateClient for MockClient {}
