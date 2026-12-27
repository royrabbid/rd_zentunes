//! The order songs play in.
use crate::library::Repeat;

#[derive(Default)]
pub struct Queue {
    items: Vec<u32>,
    /// Indices into `items`, in playing order.
    order: Vec<usize>,
    pos: usize,
    seed: u64,
}

impl Queue {
    pub fn current(&self) -> Option<u32> {
        self.order.get(self.pos).map(|i| self.items[*i])
    }

    pub fn start(&mut self, items: Vec<u32>, first: usize, shuffle: bool) {
        self.order = (0..items.len()).collect();
        self.items = items;
        self.pos = first.min(self.items.len().saturating_sub(1));
        if shuffle {
            self.set_shuffle(true);
        }
    }

    /// Reorders what comes next. The current song stays where it is playing.
    pub fn set_shuffle(&mut self, on: bool) {
        let Some(&now) = self.order.get(self.pos) else { return };
        self.order = (0..self.items.len()).collect();
        if on {
            self.mix();
            let at = self.order.iter().position(|i| *i == now).unwrap();
            self.order.swap(0, at);
            self.pos = 0;
        } else {
            self.pos = now;
        }
    }

    fn mix(&mut self) {
        if self.seed == 0 {
            self.seed = std::time::UNIX_EPOCH.elapsed().map_or(1, |d| d.as_nanos() as u64) | 1;
        }
        for i in (1..self.order.len()).rev() {
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 7;
            self.seed ^= self.seed << 17;
            self.order.swap(i, (self.seed % (i as u64 + 1)) as usize);
        }
    }

    /// Moves to the next song that `ok` accepts. `ended`: the song played to
    /// its end, rather than the user asking for the next one.
    pub fn next(&mut self, ended: bool, repeat: Repeat, shuffle: bool, ok: impl Fn(u32) -> bool) -> Option<u32> {
        if ended && repeat == Repeat::One && self.current().is_some_and(&ok) {
            return self.current();
        }
        let n = self.order.len();
        if let Some(p) = (self.pos + 1..n).find(|p| ok(self.items[self.order[*p]])) {
            self.pos = p;
            return self.current();
        }
        if repeat == Repeat::Off {
            return None;
        }
        if shuffle {
            self.mix();
        }
        self.pos = (0..n).find(|p| ok(self.items[self.order[*p]]))?;
        self.current()
    }

    pub fn previous(&mut self, ok: impl Fn(u32) -> bool) -> Option<u32> {
        self.pos = (0..self.pos.min(self.order.len())).rev().find(|p| ok(self.items[self.order[*p]]))?;
        self.current()
    }

    pub fn play_next(&mut self, ids: &[u32]) {
        for (n, id) in ids.iter().enumerate() {
            self.items.push(*id);
            self.order.insert((self.pos + 1 + n).min(self.order.len()), self.items.len() - 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(shuffle: bool) -> Queue {
        let mut q = Queue::default();
        q.start(vec![1, 2, 3, 4, 5], 1, shuffle);
        q
    }

    #[test]
    fn plays_in_order_and_skips_what_is_not_connected() {
        let mut q = queue(false);
        let ok = |id| id != 3;
        assert_eq!(q.current(), Some(2));
        assert_eq!(q.next(true, Repeat::Off, false, ok), Some(4));
        assert_eq!(q.previous(ok), Some(2));
        q.play_next(&[9, 8]);
        assert_eq!(q.next(true, Repeat::Off, false, ok), Some(9));
        assert_eq!(q.next(true, Repeat::Off, false, ok), Some(8));
        assert_eq!(q.next(true, Repeat::Off, false, ok), Some(4));
        assert_eq!(q.next(true, Repeat::Off, false, ok), Some(5));
        assert_eq!(q.next(true, Repeat::Off, false, ok), None);
        assert_eq!(q.next(true, Repeat::All, false, ok), Some(1));
        assert_eq!(q.next(true, Repeat::One, false, ok), Some(1));
        assert_eq!(q.next(false, Repeat::One, false, ok), Some(2));
        assert_eq!(q.next(true, Repeat::All, false, |_| false), None);
    }

    #[test]
    fn shuffle_plays_everything_once() {
        let mut q = queue(true);
        let mut got = vec![q.current().unwrap()];
        assert_eq!(got, [2]);
        while let Some(id) = q.next(true, Repeat::Off, true, |_| true) {
            got.push(id);
        }
        got.sort();
        assert_eq!(got, [1, 2, 3, 4, 5]);
        let now = q.current();
        q.set_shuffle(false);
        assert_eq!(q.current(), now);
        assert!(Queue::default().next(false, Repeat::All, true, |_| true).is_none());
    }
}
