//! The door of the phones (`docs/MOBILE-BUILD.md`): their own listeners, a closed list of routes,
//! pairing and the page. A client of the local API, like the desktop app.

mod agent_review_routes;
mod caller;
mod connections;
mod conversation_routes;
pub mod devices;
pub mod dto;
mod entry;
pub mod gateway;
mod guard;
mod images;
mod live;
mod once;
pub mod page;
mod pairing;
mod paths;
mod pc;
mod plug;
mod point_routes;
mod refusal;
mod review_routes;
mod routes;
mod team_routes;
mod theme_css;
mod views;
mod visible;

pub use plug::PhoneGates;
