//! The door of the phones (`docs/MOBILE-BUILD.md`): their own listeners, a closed list of routes,
//! pairing and the page. A client of the local API, like the desktop app.

mod agent_review_routes;
mod answers;
mod caller;
mod connections;
mod conversation_routes;
mod delivery_routes;
pub mod devices;
pub mod dto;
mod entry;
pub mod gateway;
mod guard;
mod images;
mod live;
mod live_views;
mod logbook_routes;
mod once;
pub mod page;
mod pairing;
mod paths;
mod pc;
mod planning_routes;
mod plug;
mod point_routes;
mod project_routes;
mod push;
mod push_routes;
mod push_watch;
mod refusal;
mod review_routes;
mod routes;
mod team_routes;
mod theme_css;
mod ticket_routes;
mod try_routes;
mod views;
mod visible;

pub use plug::PhoneGates;
