//! The subscriptions, read only: the words and the levels of the gauge of the PC.

use honeypot_i18n::{tr, trn};
use honeypot_view::gauge::{Level, WindowRow, full_name, note, rows};
use jiff::tz::TimeZone;

use crate::caller::Pc;
use crate::dto::{AccountLimitView, AccountRow, LimitLevel};
use crate::refusal::Answer;

/// Every account, in the order of the PC.
pub(crate) fn list(pc: &Pc<'_>) -> Answer<Vec<AccountRow>> {
    let view = pc.accounts()?;
    let tz = TimeZone::system();
    let harnesses = view.harnesses.iter();
    let accounts = harnesses.flat_map(|h| h.accounts.iter().map(|account| (h.harness, account)));
    let row = |(harness, account)| {
        let limits = rows(account, view.warn_from, pc.now, &tz);
        AccountRow {
            id: account.quota.clone(),
            name: full_name(harness, account),
            limits: limits.into_iter().map(limit).collect(),
            note: match account.signed_in {
                Some(false) => Some(tr("ui.accounts.signed_out")),
                _ => note(account, pc.now),
            },
        }
    };
    Ok(accounts.map(row).collect())
}

fn limit(row: WindowRow) -> AccountLimitView {
    let share = match row.used {
        Some(used) => trn("mobile_gateway.used", used),
        None => tr("ui.gauge.unknown"),
    };
    let mut when = vec![row.reset, row.read];
    when.retain(|text| !text.is_empty());
    AccountLimitView {
        name: row.name,
        used: row.used,
        share,
        level: match row.level {
            Level::Unknown => LimitLevel::Unknown,
            Level::Calm => LimitLevel::Calm,
            Level::High => LimitLevel::High,
            Level::Full => LimitLevel::Full,
        },
        when: when.join(" · "),
    }
}
