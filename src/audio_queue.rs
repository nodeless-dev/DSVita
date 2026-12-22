// The SPU still runs every 1024 cycles. Only the handoff to the host is chunked.
// One producer owns the staging buffer. Only complete chunks cross the mutex.
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const CHUNK: usize = 128;
const SPEED_QUARTERS: [u8; 10] = [4, 4, 5, 6, 7, 8, 10, 12, 16, 20];

struct Pending {
    samples: VecDeque<u32>,
    stretching: bool,
}

pub struct AudioQueue {
    pending: Mutex<Pending>,
    space: Condvar,
    ready: Condvar,
    capacity: usize,
}

pub struct Producer {
    queue: Arc<AudioQueue>,
    chunk: [u32; CHUNK],
    len: usize,
    phase: u8,
}

impl Producer {
    pub fn new(block: usize) -> Self {
        let capacity = 2 * block;
        assert!(capacity >= CHUNK);
        Self {
            queue: Arc::new(AudioQueue {
                pending: Mutex::new(Pending {
                    samples: VecDeque::with_capacity(capacity),
                    stretching: true,
                }),
                ready: Condvar::new(),
                space: Condvar::new(),
                capacity,
            }),
            chunk: [0; CHUNK],
            len: 0,
            phase: 0,
        }
    }

    pub fn start(&mut self, stretching: bool) -> Arc<AudioQueue> {
        self.len = 0;
        self.phase = 0;
        let mut pending = self.queue.pending.lock().unwrap();
        pending.samples.clear();
        pending.stretching = stretching;
        self.queue.clone()
    }

    #[inline(always)]
    pub fn push(&mut self, sample: u32, limit: u8, stretching: bool) {
        // Distribute skipped samples across fast-forward playback. Keep every
        // sample at 1x, and let unlimited mode discard old audio without waiting.
        if limit > 1 {
            self.phase += 4;
            let period = SPEED_QUARTERS.get(limit as usize).copied().unwrap_or(4);
            if self.phase < period {
                return;
            }
            self.phase -= period;
        }
        self.chunk[self.len] = sample;
        self.len += 1;
        if self.len == CHUNK {
            self.publish(limit != 0, stretching);
        }
    }

    #[inline(never)]
    fn publish(&mut self, limited: bool, stretching: bool) {
        let queue = &self.queue;
        let mut pending = queue.pending.lock().unwrap();
        while pending.samples.len() + CHUNK > queue.capacity {
            if !limited {
                pending.samples.drain(..CHUNK);
                break;
            }
            pending = queue.space.wait(pending).unwrap();
        }
        pending.stretching = stretching;
        pending.samples.extend(self.chunk);
        self.len = 0;
        if !stretching && pending.samples.len() >= queue.capacity / 2 {
            queue.ready.notify_one();
        }
    }
}

impl AudioQueue {
    pub fn read(&self, buf: &mut [u32]) -> (usize, bool) {
        let pending = self.pending.lock().unwrap();
        let (mut pending, _) = self
            .ready
            .wait_timeout_while(pending, Duration::from_millis(25), |p| !p.stretching && p.samples.len() < buf.len())
            .unwrap();
        let count = buf.len().min(pending.samples.len());
        let (a, b) = pending.samples.as_slices();
        let first = count.min(a.len());
        buf[..first].copy_from_slice(&a[..first]);
        buf[first..count].copy_from_slice(&b[..count - first]);
        pending.samples.drain(..count);
        if count > 0 {
            self.space.notify_one();
        }
        (count, pending.stretching)
    }
}

// Stereo s16, fixed-point linear interpolation. Process the two signed halves
// separately, including the interval between consecutive output buffers.
#[inline]
fn interpolate(a: u32, b: u32, fraction: i32) -> u32 {
    let mix = |x: i32, y: i32| (x + (((y - x) * fraction) >> 10)) as u16 as u32;
    mix(a as i16 as i32, b as i16 as i32) | (mix((a as i32) >> 16, (b as i32) >> 16) << 16)
}

pub fn render_audio<const IN: usize, const OUT: usize>(buf: &mut [u32; IN], count: usize, last: &mut u32, out: &mut [u32; OUT]) {
    // SoundTouch can return short or empty blocks. Fade out instead of
    // replaying stale data or indefinitely holding a nonzero DC level.
    if count < IN {
        let start = if count == 0 { *last } else { buf[count - 1] };
        let fade = (IN - count).min(64);
        for i in 0..fade {
            buf[count + i] = interpolate(start, 0, ((i + 1) * 1024 / fade) as i32);
        }
        buf[count + fade..].fill(0);
    }
    for (i, dst) in out.iter_mut().enumerate() {
        let pos = i * IN;
        let index = pos / OUT;
        let prev = if index == 0 { *last } else { buf[index - 1] };
        *dst = interpolate(prev, buf[index], ((pos % OUT) * 1024 / OUT) as i32);
    }
    *last = buf[IN - 1];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backpressure_preserves_order_across_wraps() {
        let mut producer = Producer::new(699);
        let queue = producer.start(false);
        let writer = std::thread::spawn(move || {
            for i in 0..699 * 128 {
                producer.push(i, 1, false);
            }
        });
        let mut buf = [0; 699];
        let mut expected = 0;
        while expected < 699 * 128 {
            let (n, stretch) = queue.read(&mut buf);
            assert!(!stretch);
            for &sample in &buf[..n] {
                assert_eq!(sample, expected);
                expected += 1;
            }
        }
        writer.join().unwrap();
    }

    #[test]
    fn speed_limits_and_restart() {
        for (limit, rate) in SPEED_QUARTERS.into_iter().enumerate() {
            let mut producer = Producer::new(CHUNK);
            let queue = producer.start(true);
            for i in 0..CHUNK * rate as usize / 4 {
                producer.push(i as u32, limit as u8, true);
            }
            let mut buf = [0; CHUNK];
            assert_eq!(queue.read(&mut buf), (CHUNK, true));
            for i in 0..(CHUNK * 4 + 1) {
                producer.push(i as u32, 0, true);
            }
            assert_eq!(queue.read(&mut buf).0, CHUNK);
            assert_eq!(buf[0], (CHUNK * 2) as u32);
            producer.start(true);
            assert_eq!(queue.read(&mut buf).0, 0);
        }
    }

    #[test]
    fn stereo_boundary_and_underrun() {
        let mut buf = [0x80007fff; 128];
        let mut out = [0; 256];
        let mut last = 0x7fff8000;
        render_audio(&mut buf, 128, &mut last, &mut out);
        assert_eq!(&out[..3], &[0x7fff8000, 0xffffffff, 0x80007fff]);
        assert_eq!(last, 0x80007fff);
        render_audio(&mut buf, 0, &mut last, &mut out);
        assert_eq!(out[0], 0x80007fff);
        assert!(out[128..].iter().all(|&x| x == 0));
        assert_eq!(last, 0);
    }
}
