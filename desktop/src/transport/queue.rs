use crate::protocol::{Frame, MessageType};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

const CAPACITY: usize = 8;
const KEYFRAME_DELAY: Duration = Duration::from_millis(200);

pub(super) struct Packet {
    pub frame: Frame,
    pub received_at: Instant,
}

#[derive(Default)]
pub(super) struct FrameQueue {
    pub reconfigure_revision: u64,
    pub config: Option<Arc<Frame>>,
    frames: VecDeque<Packet>,
    pub dropped_frames: u64,
    synchronized: bool,
    waiting_since: Option<Instant>,
    last_request: Option<Instant>,
}

impl FrameQueue {
    pub fn reset(&mut self, now: Instant) {
        self.reconfigure_revision = self.reconfigure_revision.wrapping_add(1);
        self.wait_for_keyframe(now);
    }

    pub fn wait_for_keyframe(&mut self, now: Instant) {
        self.dropped_frames += self.frames.len() as u64;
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
                    self.wait_for_keyframe(now);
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
                    self.dropped_frames += 1;
                    self.waiting_since.get_or_insert(now);
                }
            }
            _ => unreachable!("the reader handles control messages"),
        }
    }

    pub fn pop(&mut self) -> Option<Packet> {
        self.frames.pop_front()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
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

    fn push(queue: &mut FrameQueue, msg_type: MessageType, timestamp_ms: u32, now: Instant) {
        queue.store(
            Frame {
                msg_type,
                timestamp_ms,
                payload: vec![1],
            },
            now,
        );
    }

    fn burst(queue: &mut FrameQueue, now: Instant) {
        push(queue, MessageType::H264Keyframe, 1, now);
        for timestamp in 2..=8 {
            push(queue, MessageType::H264Delta, timestamp, now);
        }
    }

    #[test]
    fn burst_keeps_all_eight_frames_in_order() {
        let mut queue = FrameQueue::default();
        let now = Instant::now();
        burst(&mut queue, now);
        for timestamp in 1..=8 {
            assert_eq!(queue.pop().unwrap().frame.timestamp_ms, timestamp);
        }
        assert!(queue.pop().is_none());
        assert!(!queue.needs_keyframe(now + Duration::from_millis(200)));
    }

    #[test]
    fn overflow_drops_stale_frames_until_an_idr_and_keeps_config() {
        let mut queue = FrameQueue::default();
        let now = Instant::now();
        push(&mut queue, MessageType::H264Config, 0, now);
        let revision = queue.reconfigure_revision;
        burst(&mut queue, now);
        push(&mut queue, MessageType::H264Delta, 9, now);
        push(&mut queue, MessageType::H264Delta, 10, now);
        assert!(queue.pop().is_none());
        assert_eq!(queue.dropped_frames, 10);
        assert_eq!(queue.reconfigure_revision, revision);
        assert_eq!(queue.config.as_ref().unwrap().timestamp_ms, 0);
        let request_at = now + Duration::from_millis(200);
        assert!(!queue.needs_keyframe(request_at - Duration::from_millis(1)));
        assert!(queue.needs_keyframe(request_at));
        assert!(!queue.needs_keyframe(request_at));
        push(&mut queue, MessageType::H264Keyframe, 11, request_at);
        push(&mut queue, MessageType::H264Delta, 12, request_at);
        assert!(!queue.needs_keyframe(request_at + Duration::from_secs(1)));
        assert_eq!(queue.dropped_frames, 10);
        assert_eq!(queue.reconfigure_revision, revision);
        assert_eq!(queue.pop().unwrap().frame.timestamp_ms, 11);
        assert_eq!(queue.pop().unwrap().frame.timestamp_ms, 12);
    }
}
