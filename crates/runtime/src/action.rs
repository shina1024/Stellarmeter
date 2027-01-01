use anyhow::{Result, ensure};

#[derive(Default)]
pub struct CommandBudget(usize);

impl CommandBudget {
    pub fn count(&mut self, name: &str, count: usize) -> Result<()> {
        self.0 = self.0.saturating_add(count);
        ensure!(self.0 <= 1024, "action loop or command limit in [{name}]");
        Ok(())
    }
}

fn execute_body(input: &str) -> Option<&str> {
    let rest = input.strip_prefix('!')?;
    rest.get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("execute"))
        .map(|_| &rest[7..])
}

pub fn split(input: &str, mut incomplete: impl FnMut()) -> Vec<&str> {
    let mut actions = Vec::new();
    let mut pending = vec![input.trim()];
    while let Some(input) = pending.pop() {
        let mut rest = if let Some(body) = execute_body(input) {
            body
        } else if input.starts_with('[') {
            input
        } else {
            if !input.is_empty() {
                actions.push(input);
            }
            continue;
        };
        while let Some(start) = rest.find('[') {
            rest = &rest[start..];
            let mut depth = 0;
            let mut quoted = false;
            let Some(end) = rest.char_indices().find_map(|(idx, ch)| {
                match ch {
                    '"' => quoted = !quoted,
                    '[' if !quoted => depth += 1,
                    ']' if !quoted => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(idx);
                        }
                    }
                    _ => {}
                }
                None
            }) else {
                incomplete();
                break;
            };
            let action = rest[1..end].trim();
            rest = &rest[end + 1..];
            if let Some(body) = execute_body(action) {
                if let Some(next) = rest.find('[') {
                    pending.push(&rest[next..]);
                }
                rest = body;
            } else if !action.is_empty() {
                actions.push(action);
            }
        }
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_execute_resumes_outer_commands_and_reports_partial_input() {
        let mut warnings = 0;
        let actions = split(
            r#"[!Execute [!A][!Execute [!B "]"]][!C]] ignored [!D][!E"#,
            || warnings += 1,
        );
        assert_eq!(actions, ["!A", r#"!B "]""#, "!C", "!D"]);
        assert_eq!(warnings, 1);
    }

    #[test]
    fn command_limit_is_shared_across_sources() {
        let mut budget = CommandBudget::default();
        budget.count("a", 1023).unwrap();
        budget.count("b", 1).unwrap();
        assert!(budget.count("c", 1).is_err());
    }
}
