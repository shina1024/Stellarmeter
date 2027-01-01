mod runner;
#[cfg(test)]
mod tests;

use crate::section::Section;
pub use runner::Timers;
pub use stellarmeter_runtime::timer::Request;
use stellarmeter_runtime::timer::{self, CommandError, List, Step};

pub fn command(section: &Section, value: &str) -> Option<Request> {
    let quiet = section.enabled("ignorewarnings");
    let (level, message) = match timer::command(&section.name, &section.options, quiet, value) {
        Ok(request) => return Some(request),
        Err(CommandError::Unknown) => ("Error", format!("Unknown command: {value}")),
        Err(CommandError::InvalidIndex(_)) if quiet => return None,
        Err(CommandError::InvalidIndex(index)) => ("Warning", format!("Invalid index '{index}'")),
    };
    crate::debug::push_log(level, section.name.clone(), message.clone());
    eprintln!("[{}] {message}", section.name);
    None
}
