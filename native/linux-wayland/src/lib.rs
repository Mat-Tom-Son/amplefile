//! Native portal, media and emulated-input adapters. These APIs carry no app,
//! Chat or approval policy. The host owns setup and accepted-turn authority.
pub mod capture;
pub mod ei;
mod keyboard;
pub mod portal;
pub mod seat;

pub mod compositor;
pub mod input;
pub mod session_lock;
pub mod virtual_input;

mod linear_frame;
