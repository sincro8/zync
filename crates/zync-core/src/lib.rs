//! Core of Zync: everything that depends neither on FUSE nor on the UI.
//!
//! Configuration ([`config`], [`paths`]), sign-in and token storage ([`auth`]), the Drive API
//! client ([`drive`]), the per-account database ([`store`]), the content cache ([`cache`]) and
//! folder listing ([`sync`]). See `docs/02-arquitetura.md`.

pub mod account;
pub mod auth;
pub mod cache;
pub mod catalog;
pub mod config;
pub mod dbus;
pub mod docs;
pub mod drive;
pub mod email;
pub mod fmt;
pub mod i18n;
pub mod mounts;
pub mod paths;
pub mod retry;
pub mod store;
pub mod sync;
pub mod time;
pub mod transfers;
pub mod write;

pub use email::Email;
