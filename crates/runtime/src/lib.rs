#![forbid(unsafe_code)]

pub mod action;
pub mod timer;

pub type Input = Option<std::sync::Arc<[String]>>;
