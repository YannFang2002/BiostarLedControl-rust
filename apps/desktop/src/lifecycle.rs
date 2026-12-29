/// Tracks ownership boundaries that must remain true across native window recreation.
#[derive(Debug, Default)]
pub struct Lifecycle {
    tray_created: bool,
    window_created: bool,
    exiting: bool,
}

impl Lifecycle {
    pub fn ensure_tray(&mut self) -> bool {
        if self.tray_created || self.exiting {
            false
        } else {
            self.tray_created = true;
            true
        }
    }

    pub fn open_window(&mut self) -> bool {
        if self.window_created || self.exiting {
            false
        } else {
            self.window_created = true;
            true
        }
    }

    pub fn close_window(&mut self) {
        self.window_created = false;
    }

    pub fn begin_exit(&mut self) -> bool {
        if self.exiting {
            false
        } else {
            self.exiting = true;
            self.window_created = false;
            self.tray_created = false;
            true
        }
    }

    #[cfg(test)]
    pub fn tray_exists(&self) -> bool {
        self.tray_created
    }

    #[cfg(test)]
    pub fn window_exposed(&self) -> bool {
        self.window_created
    }

    pub fn is_exiting(&self) -> bool {
        self.exiting
    }
}

#[cfg(test)]
mod tests {
    use super::Lifecycle;

    #[test]
    fn reopening_never_creates_a_second_tray_or_concurrent_window_owner() {
        let mut lifecycle = Lifecycle::default();
        assert!(lifecycle.ensure_tray());
        assert!(!lifecycle.ensure_tray());
        assert!(lifecycle.open_window());
        assert!(!lifecycle.open_window());
        lifecycle.close_window();
        assert!(lifecycle.tray_exists());
        assert!(lifecycle.open_window());
        assert!(!lifecycle.is_exiting());
    }

    #[test]
    fn exit_is_once_only_and_prevents_late_window_or_tray_creation() {
        let mut lifecycle = Lifecycle::default();
        assert!(lifecycle.ensure_tray());
        assert!(lifecycle.open_window());
        assert!(lifecycle.begin_exit());
        assert!(!lifecycle.begin_exit());
        assert!(!lifecycle.tray_exists());
        assert!(!lifecycle.window_exposed());
        assert!(!lifecycle.open_window());
        assert!(!lifecycle.ensure_tray());
    }
}
