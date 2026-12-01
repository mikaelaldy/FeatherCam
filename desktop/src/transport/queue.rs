use crate::protocol::{Frame, MessageType};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

const CAPACITY: usize = 3;
const KEYFRAME_DELAY: Duration = Duration::from_millis(300);

pub(super) struct Packet {
    pub frame: Frame,
    pub received_at: Instant,
}

#[derive(Default)]
pub(super) struct FrameQueue {
    pub revision: u64,
    pub config: Option<Arc<Frame>>,
    frames: VecDeque<Packet>,
    synchronized: bool,
    waiting_since: Option<Instant>,
    last_request: Option<Instant>,
}

impl FrameQueue {
    pub fn reset(&mut self, now: Instant) {
        self.revision = self.revision.wrapping_add(1);
        self.frames.clear();
        self.synchronized = false;
        self.waiting_since.get_or_insert(now);
    }

    pub fn store(&mut self, frame: Frame, now: Instant) {
        match frame.msg_type {
            MessageType::H264Config => {
                if !self
                    .config
                    .as_ref()
                    .is_some_and(|old| old.payload == frame.payload)
                {
                    self.reset(now);
                    self.config = Some(Arc::new(frame));
                }
            }
            MessageType::H264Keyframe | MessageType::H264Delta => {
                if self.frames.len() == CAPACITY {
                    self.reset(now);
                }
                if frame.msg_type == MessageType::H264Keyframe {
                    self.synchronized = true;
                    self.waiting_since = None;
                    self.last_request = None;
                }
                if self.synchronized {
                    self.frames.push_back(Packet {
                        frame,
                        received_at: now,
                    });
                } else {
                    self.waiting_since.get_or_insert(now);
                }
            }
            _ => unreachable!("the reader handles control messages"),
        }
    }

    pub fn pop(&mut self) -> Option<Packet> {
        self.frames.pop_front()
    }

    pub fn needs_keyframe(&mut self, now: Instant) -> bool {
        let due = self
            .waiting_since
            .is_some_and(|since| now.duration_since(since) >= KEYFRAME_DELAY)
            && self
                .last_request
                .is_none_or(|request| now.duration_since(request) >= KEYFRAME_DELAY);
        if due {
            self.last_request = Some(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_drops_stale_frames_until_an_idr_and_keeps_config() {
        let mut queue = FrameQueue::default();
        let now = Instant::now();
        let push = |queue: &mut FrameQueue, msg_type, timestamp_ms| {
            queue.store(
                Frame {
                    msg_type,
                    timestamp_ms,
                    payload: vec![1],
                },
                now,
            );
        };
        push(&mut queue, MessageType::H264Config, 0);
        push(&mut queue, MessageType::H264Keyframe, 1);
        push(&mut queue, MessageType::H264Delta, 2);
        push(&mut queue, MessageType::H264Delta, 3);
        assert_eq!(queue.frames.len(), CAPACITY);
        let revision = queue.revision;
        push(&mut queue, MessageType::H264Delta, 4);
        push(&mut queue, MessageType::H264Delta, 5);
        assert!(queue.pop().is_none());
        assert_ne!(queue.revision, revision);
        assert_eq!(queue.config.as_ref().unwrap().timestamp_ms, 0);
        assert!(!queue.needs_keyframe(now + KEYFRAME_DELAY - Duration::from_millis(1)));
        assert!(queue.needs_keyframe(now + KEYFRAME_DELAY));
        assert!(!queue.needs_keyframe(now + KEYFRAME_DELAY));
        push(&mut queue, MessageType::H264Keyframe, 6);
        push(&mut queue, MessageType::H264Delta, 7);
        assert!(!queue.needs_keyframe(now + KEYFRAME_DELAY * 3));
        assert_eq!(queue.pop().unwrap().frame.timestamp_ms, 6);
        assert_eq!(queue.pop().unwrap().frame.timestamp_ms, 7);
    }
}
