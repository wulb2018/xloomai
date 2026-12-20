//! 每根线有独立的序号空间。旧值只等退役时已进入的读者。
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};
struct State<T> {
    next: u64,
    active: BTreeSet<u64>,
    retired: VecDeque<(u64, T)>,
}
pub struct Generations<T>(Arc<Mutex<State<T>>>);
impl<T> Default for Generations<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(State {
            next: 0,
            active: BTreeSet::new(),
            retired: VecDeque::new(),
        })))
    }
}
pub struct Reader<T> {
    state: Arc<Mutex<State<T>>>,
    id: u64,
}
impl<T> Generations<T> {
    pub fn enter(&self) -> Reader<T> {
        let mut s = self.0.lock().unwrap();
        s.next += 1;
        let id = s.next;
        s.active.insert(id);
        Reader {
            state: self.0.clone(),
            id,
        }
    }
    pub fn retire(&self, value: T) {
        let mut s = self.0.lock().unwrap();
        if let Some(&last) = s.active.last() {
            s.retired.push_back((last, value))
        }
    }
}
impl<T> Drop for Reader<T> {
    fn drop(&mut self) {
        let mut free = vec![];
        let mut s = self.state.lock().unwrap();
        s.active.remove(&self.id);
        let oldest = s.active.first().copied();
        while s
            .retired
            .front()
            .is_some_and(|(cutoff, _)| oldest.is_none_or(|n| n > *cutoff))
        {
            free.push(s.retired.pop_front().unwrap());
        }
        drop(s);
    }
}
