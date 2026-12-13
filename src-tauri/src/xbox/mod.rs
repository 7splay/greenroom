//! Xbox network services: sign-in (XAL/SISU), request signing and the read-only APIs the app uses.

pub mod captures;
pub mod consoles;
pub mod error;
pub mod gamepass;
pub mod games;
pub mod http;
pub mod images;
pub mod log;
pub mod profile;
pub mod remote;
pub mod service;
pub mod signing;
pub mod storage;
pub mod xal;

pub use error::{Error, Result};
