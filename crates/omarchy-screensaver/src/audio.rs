use std::sync::atomic::{AtomicUsize, Ordering};

pub const NATIVE_BANDS: usize = 64;

unsafe extern "C" {
    fn audio_spectrum_start(num_bands: libc::c_int) -> libc::c_int;
    fn audio_spectrum_stop();
    fn audio_spectrum_get(
        out_bands: *mut libc::c_float,
        out_peaks: *mut libc::c_float,
        count: libc::c_int,
    ) -> libc::c_int;
}

static WORKER_USERS: AtomicUsize = AtomicUsize::new(0);

pub struct AudioEngine {
    pub bar_count: usize,
    running: bool,
    bands_buf: Vec<f32>,
    peaks_buf: Vec<f32>,
}

impl AudioEngine {
    pub fn new(bar_count: usize) -> Self {
        Self {
            bar_count: bar_count.clamp(8, NATIVE_BANDS),
            running: false,
            bands_buf: vec![0.0; NATIVE_BANDS],
            peaks_buf: vec![0.0; NATIVE_BANDS],
        }
    }

    pub fn is_available(&self) -> bool {
        true
    }

    pub fn start(&mut self, bar_count: Option<usize>) -> bool {
        if let Some(bc) = bar_count {
            self.bar_count = bc.clamp(8, NATIVE_BANDS);
        }
        if self.running {
            return true;
        }
        let prev = WORKER_USERS.fetch_add(1, Ordering::SeqCst);
        if prev == 0 {
            let ok = unsafe { audio_spectrum_start(NATIVE_BANDS as libc::c_int) };
            if ok == 0 {
                WORKER_USERS.fetch_sub(1, Ordering::SeqCst);
                return false;
            }
        }
        self.running = true;
        true
    }

    pub fn stop(&mut self) {
        if !self.running {
            return;
        }
        self.running = false;
        let prev = WORKER_USERS.fetch_sub(1, Ordering::SeqCst);
        if prev == 1 {
            unsafe { audio_spectrum_stop() };
        }
    }

    pub fn get_spectrum(&mut self, count: Option<usize>) -> (Vec<f64>, Vec<f64>, bool) {
        let req = count.unwrap_or(self.bar_count).clamp(8, NATIVE_BANDS);
        if !self.running {
            return (vec![0.0; req], vec![0.0; req], false);
        }
        let has_signal = unsafe {
            audio_spectrum_get(
                self.bands_buf.as_mut_ptr(),
                self.peaks_buf.as_mut_ptr(),
                NATIVE_BANDS as libc::c_int,
            ) != 0
        };
        if !has_signal {
            return (vec![0.0; req], vec![0.0; req], false);
        }
        if req == NATIVE_BANDS {
            let b = self.bands_buf.iter().map(|&v| v as f64).collect();
            let p = self.peaks_buf.iter().map(|&v| v as f64).collect();
            return (b, p, true);
        }
        let mut bands = Vec::with_capacity(req);
        let mut peaks = Vec::with_capacity(req);
        let step = NATIVE_BANDS as f64 / req as f64;
        for i in 0..req {
            let lo = (i as f64 * step) as usize;
            let hi = (((i + 1) as f64 * step) as usize).max(lo + 1).min(NATIVE_BANDS);
            let mut max_b = 0.0_f64;
            let mut max_p = 0.0_f64;
            for j in lo..hi {
                max_b = max_b.max(self.bands_buf[j] as f64);
                max_p = max_p.max(self.peaks_buf[j] as f64);
            }
            bands.push(max_b);
            peaks.push(max_p);
        }
        (bands, peaks, true)
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop();
    }
}
