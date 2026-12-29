use led_win::StartupState;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Read,
    Set(bool),
    Migrate,
}

#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub state: Option<StartupState>,
    pub pending: Option<Operation>,
    pub error: Option<String>,
    pub confirm_move: bool,
}

impl Settings {
    pub fn begin(&mut self, op: Operation) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let valid = match op {
            Operation::Read => true,
            Operation::Set(_) => matches!(
                self.state,
                Some(StartupState::Enabled | StartupState::Disabled)
            ),
            Operation::Migrate => {
                self.state == Some(StartupState::DifferentLocation) && self.confirm_move
            }
        };
        if valid {
            self.pending = Some(op);
            self.confirm_move = false;
            self.error = None;
        }
        valid
    }

    pub fn finish(&mut self, result: Result<StartupState, String>) {
        let request = self.pending.take();
        match result {
            Ok(state) => {
                self.state = Some(state);
                self.error = None;
            }
            Err(error) => {
                if request == Some(Operation::Read) {
                    self.state = None;
                }
                self.error = Some(error);
            }
        }
    }
}

pub fn execute(operation: Operation) -> Result<StartupState, String> {
    let expected = match operation {
        Operation::Read => return led_win::read_startup(),
        Operation::Set(enabled) => {
            led_win::set_startup(enabled)?;
            if enabled {
                StartupState::Enabled
            } else {
                StartupState::Disabled
            }
        }
        Operation::Migrate => {
            led_win::startup::migrate_startup()?;
            StartupState::Enabled
        }
    };
    let state = led_win::read_startup()?;
    if state != expected {
        return Err("登录任务读回与请求不一致，请刷新后确认。".into());
    }
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_requires_a_separate_confirmation_and_errors_retain_last_state() {
        let mut settings = Settings::default();
        assert!(!settings.begin(Operation::Set(true)));
        assert!(settings.begin(Operation::Read));
        assert!(!settings.begin(Operation::Read));
        settings.finish(Ok(StartupState::DifferentLocation));
        assert!(!settings.begin(Operation::Set(false)));
        assert!(!settings.begin(Operation::Migrate));
        settings.confirm_move = true;
        assert!(settings.begin(Operation::Migrate));
        settings.finish(Err("拒绝访问".into()));
        assert_eq!(settings.state, Some(StartupState::DifferentLocation));
        assert!(!settings.confirm_move);
        assert!(settings.error.is_some());
    }
    #[test]
    fn toggle_waits_for_confirmation_and_returns_to_previous_state_on_failure() {
        let mut settings = Settings::default();
        for (op, state) in [
            (Operation::Read, StartupState::Disabled),
            (Operation::Set(true), StartupState::Enabled),
            (Operation::Set(false), StartupState::Disabled),
        ] {
            assert!(settings.begin(op));
            assert!(!settings.begin(Operation::Set(true)));
            settings.finish(Ok(state));
            assert_eq!(settings.state, Some(state));
        }
        assert!(settings.begin(Operation::Set(true)));
        settings.finish(Err("任务不可用".into()));
        assert_eq!(settings.state, Some(StartupState::Disabled));
        assert!(settings.begin(Operation::Read));
        settings.finish(Err("查询失败".into()));
        assert!(!settings.begin(Operation::Set(true)));
    }
}
