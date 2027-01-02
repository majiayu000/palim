use std::collections::VecDeque;

// Most stable identities occur only once. Store their index inline, and
// allocate a FIFO only when that identity actually repeats.
#[derive(Default)]
pub(super) enum IndexQueue {
    #[default]
    Empty,
    One(usize),
    Many(VecDeque<usize>),
}

impl IndexQueue {
    pub(super) fn push_back(&mut self, index: usize) {
        match self {
            Self::Empty => *self = Self::One(index),
            Self::One(first) => {
                let mut queue = VecDeque::new();
                queue.push_back(*first);
                queue.push_back(index);
                *self = Self::Many(queue);
            }
            Self::Many(queue) => queue.push_back(index),
        }
    }

    pub(super) fn pop_front(&mut self) -> Option<usize> {
        match self {
            Self::Empty => None,
            Self::One(index) => {
                let index = *index;
                *self = Self::Empty;
                Some(index)
            }
            Self::Many(queue) => queue.pop_front(),
        }
    }
}
