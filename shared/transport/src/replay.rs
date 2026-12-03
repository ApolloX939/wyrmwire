//! Refusing replayed packets: each packet's counter may be accepted once,
//! and counters too far behind the newest are refused.

/// How many counters behind the newest are still accepted.
pub const WINDOW: usize = 1024;

const WORDS: usize = WINDOW / 64;

/// Which recent counters have been seen, as a ring of bits.
#[derive(Debug, Clone, Default)]
pub struct ReplayWindow {
    newest: Option<u64>,
    seen: [u64; WORDS],
}

impl ReplayWindow {
    /// Whether `counter` would be accepted. Changes nothing.
    pub fn check(&self, counter: u64) -> bool {
        match self.newest {
            None => true,
            Some(newest) if counter > newest => true,
            Some(newest) if newest - counter >= WINDOW as u64 => false,
            Some(_) => !self.is_seen(counter),
        }
    }

    /// Accepts `counter` if it's new and recent enough, and remembers it.
    pub fn accept(&mut self, counter: u64) -> bool {
        if !self.check(counter) {
            return false;
        }
        match self.newest {
            Some(newest) if counter <= newest => {}
            Some(newest) if counter - newest < WINDOW as u64 => {
                for skipped in newest + 1..=counter {
                    self.set_seen(skipped, false);
                }
                self.newest = Some(counter);
            }
            _ => {
                self.seen = [0; WORDS];
                self.newest = Some(counter);
            }
        }
        self.set_seen(counter, true);
        true
    }

    fn position(counter: u64) -> (usize, u64) {
        let bit = (counter % WINDOW as u64) as usize;
        (bit / 64, 1 << (bit % 64))
    }

    fn is_seen(&self, counter: u64) -> bool {
        let (word, mask) = Self::position(counter);
        self.seen[word] & mask != 0
    }

    fn set_seen(&mut self, counter: u64, seen: bool) {
        let (word, mask) = Self::position(counter);
        if seen {
            self.seen[word] |= mask;
        } else {
            self.seen[word] &= !mask;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_are_accepted_once() {
        let mut window = ReplayWindow::default();
        assert!(window.accept(0));
        assert!(!window.accept(0));
        assert!(window.accept(1));
        assert!(!window.accept(1));
    }

    #[test]
    fn late_counters_inside_the_window_are_accepted() {
        let mut window = ReplayWindow::default();
        assert!(window.accept(10));
        assert!(window.accept(3));
        assert!(window.accept(9));
        assert!(!window.accept(3));
        assert!(window.accept(20));
        assert!(window.accept(4));
    }

    #[test]
    fn counters_too_far_behind_are_refused() {
        let mut window = ReplayWindow::default();
        let newest = WINDOW as u64 + 100;
        assert!(window.accept(newest));
        assert!(window.accept(newest - WINDOW as u64 + 1));
        assert!(!window.accept(newest - WINDOW as u64));
        assert!(!window.accept(0));
    }

    #[test]
    fn a_big_jump_forgets_the_old_window() {
        let mut window = ReplayWindow::default();
        assert!(window.accept(5));
        assert!(window.accept(1_000_000));
        assert!(!window.accept(5));
        assert!(window.accept(999_999));
        assert!(!window.accept(1_000_000));
    }

    #[test]
    fn check_does_not_accept() {
        let mut window = ReplayWindow::default();
        assert!(window.check(7));
        assert!(window.check(7));
        assert!(window.accept(7));
        assert!(!window.check(7));
    }

    #[test]
    fn the_window_is_1024_packets() {
        assert_eq!(WINDOW, 1024);
    }
}
