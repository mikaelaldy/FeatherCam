use super::{
    DecodedFrame, DecoderBackend, DecoderError, FrameDecoder, has_coded_picture,
    validate_dimensions, validate_payload,
};
use std::{
    collections::VecDeque,
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const INPUT_CAPACITY: usize = 8;
pub(super) const MAX_STARTUP_BYTES: usize = 8 * 1024 * 1024;
const MAX_PENDING_TIMESTAMPS: usize = 256;

pub(crate) fn ffmpeg_command() -> Command {
    #[cfg(windows)]
    if let Some(path) = std::env::var_os("PATH") {
        // Killing Scoop's shim can leave the real FFmpeg process holding the pipes.
        if let Some(executable) = std::env::split_paths(&path)
            .map(|directory| directory.join("ffmpeg.exe"))
            .find(|file| file.is_file())
        {
            if let Ok(shim) = std::fs::read_to_string(executable.with_extension("shim")) {
                for line in shim.lines() {
                    if let Some((key, value)) = line.split_once('=')
                        && key.trim() == "path"
                        && let Some(path) = value
                            .trim()
                            .strip_prefix('"')
                            .and_then(|value| value.strip_suffix('"'))
                        && std::path::Path::new(path).is_file()
                    {
                        return Command::new(path);
                    }
                }
            }
            return Command::new(executable);
        }
    }
    Command::new("ffmpeg")
}

pub struct FfmpegDecoder {
    process: Option<Process>,
    size: FrameSize,
    backend: DecoderBackend,
    startup: Option<Startup>,
}

impl FfmpegDecoder {
    pub fn new(width: u32, height: u32) -> Result<Self, DecoderError> {
        Self::with_replay(width, height, Vec::new())
    }

    pub(super) fn with_replay(
        width: u32,
        height: u32,
        replay: Vec<Input>,
    ) -> Result<Self, DecoderError> {
        Self::start(width, height, "d3d11va", replay)
    }

    fn start(
        width: u32,
        height: u32,
        accelerator: &str,
        replay: Vec<Input>,
    ) -> Result<Self, DecoderError> {
        let size = FrameSize::new(width, height)?;
        let mut decoder = Self {
            process: None,
            size,
            backend: DecoderBackend::D3d11va,
            startup: None,
        };
        decoder.start_preferred(accelerator, replay)?;
        Ok(decoder)
    }

    fn start_preferred(
        &mut self,
        accelerator: &str,
        replay: Vec<Input>,
    ) -> Result<(), DecoderError> {
        if cfg!(windows) {
            match Process::spawn(self.size, Some(accelerator), replay.clone()) {
                Ok(process) => {
                    self.process = Some(process);
                    self.backend = DecoderBackend::D3d11va;
                    self.startup = Some(Startup {
                        bytes: replay.iter().map(|input| input.bytes.len()).sum(),
                        inputs: replay,
                    });
                    return Ok(());
                }
                Err(error) => tracing::warn!(%error, "could not start D3D11VA FFmpeg"),
            }
        }
        self.start_cpu(replay)
    }

    fn start_cpu(&mut self, replay: Vec<Input>) -> Result<(), DecoderError> {
        self.backend = DecoderBackend::Cpu;
        self.startup = None;
        self.process = Some(Process::spawn(self.size, None, replay).map_err(DecoderError::Start)?);
        Ok(())
    }

    fn recover_if_stopped(&mut self) -> Result<(), DecoderError> {
        let process = self
            .process
            .as_ref()
            .ok_or_else(|| DecoderError::Stopped(String::new()))?;
        let state = process.state.0.lock().unwrap();
        if state.produced_frame {
            self.startup = None;
        }
        let Some(reason) = state.stopped.clone() else {
            return Ok(());
        };
        drop(state);

        let mut process = self.process.take().unwrap();
        process.stop();
        let detail = process.diagnostic.lock().unwrap();
        let reason = if detail.is_empty() {
            reason
        } else {
            format!("{reason}. {detail}")
        };
        if self.backend == DecoderBackend::Cpu {
            return Err(DecoderError::Stopped(format!(": {reason}")));
        }

        tracing::warn!(%reason, "D3D11VA stopped, switching to CPU decoding");
        let replay = self.startup.take().map(|startup| startup.inputs);
        let needs_keyframe = replay.is_none();
        self.start_cpu(replay.unwrap_or_default())?;
        if needs_keyframe {
            return Err(DecoderError::KeyframeRequired);
        }
        Ok(())
    }
}

impl FrameDecoder for FfmpegDecoder {
    fn push_nal(&mut self, annex_b: &[u8], timestamp_ms: u32) -> Result<(), DecoderError> {
        validate_payload(annex_b)?;
        self.recover_if_stopped()?;
        let mut input = Input::new(annex_b, timestamp_ms);

        loop {
            let process = self.process.as_ref().unwrap();
            match process.input.as_ref().unwrap().try_send(input.clone()) {
                Ok(()) => {
                    if let Some(startup) = &mut self.startup {
                        startup.bytes += input.bytes.len();
                        if startup.bytes > MAX_STARTUP_BYTES
                            || startup.inputs.len() >= MAX_PENDING_TIMESTAMPS
                        {
                            self.startup = None;
                        } else {
                            startup.inputs.push(input);
                        }
                    }
                    return Ok(());
                }
                Err(TrySendError::Full(_)) => return Err(DecoderError::InputFull),
                Err(TrySendError::Disconnected(unsent)) => {
                    process.mark_stopped("FFmpeg input closed");
                    self.recover_if_stopped()?;
                    input = unsent;
                }
            }
        }
    }

    fn try_recv_frame(&mut self) -> Result<Option<DecodedFrame>, DecoderError> {
        self.recv_frame_timeout(Duration::ZERO)
    }

    fn recv_frame_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<DecodedFrame>, DecoderError> {
        let start = Instant::now();
        loop {
            self.recover_if_stopped()?;
            let (state, ready) = &*self.process.as_ref().unwrap().state;
            let state = state.lock().unwrap();
            let remaining = timeout.saturating_sub(start.elapsed());
            let (mut state, _) = ready
                .wait_timeout_while(state, remaining, |state| {
                    state.latest.is_none() && state.stopped.is_none()
                })
                .unwrap();
            if let Some(frame) = state.latest.take() {
                self.startup = None;
                return Ok(Some(frame));
            }
            if state.stopped.is_none() {
                return Ok(None);
            }
        }
    }

    fn reconfigure(&mut self, width: u32, height: u32) -> Result<(), DecoderError> {
        let size = FrameSize::new(width, height)?;
        self.process = None;
        self.size = size;
        if self.backend == DecoderBackend::Cpu {
            self.start_cpu(Vec::new())
        } else {
            self.start_preferred("d3d11va", Vec::new())
        }
    }

    fn backend(&self) -> DecoderBackend {
        self.backend
    }
}

#[derive(Clone)]
pub(super) struct Input {
    pub(super) bytes: Arc<[u8]>,
    pub(super) timestamp_ms: Option<u32>,
}

impl Input {
    pub(super) fn new(bytes: &[u8], timestamp_ms: u32) -> Self {
        Self {
            bytes: Arc::from(bytes),
            timestamp_ms: has_coded_picture(bytes).then_some(timestamp_ms),
        }
    }
}

#[derive(Default)]
struct Startup {
    bytes: usize,
    inputs: Vec<Input>,
}

#[derive(Clone, Copy)]
struct FrameSize {
    width: u32,
    height: u32,
    bytes: usize,
}

impl FrameSize {
    fn new(width: u32, height: u32) -> Result<Self, DecoderError> {
        let bytes = validate_dimensions(width, height)?;
        Ok(Self {
            width,
            height,
            bytes,
        })
    }
}

#[derive(Default)]
struct Output {
    timestamps: VecDeque<u32>,
    latest: Option<DecodedFrame>,
    produced_frame: bool,
    stopped: Option<String>,
}

type SharedOutput = Arc<(Mutex<Output>, Condvar)>;

struct Process {
    child: Child,
    input: Option<SyncSender<Input>>,
    state: SharedOutput,
    diagnostic: Arc<Mutex<String>>,
    workers: Vec<JoinHandle<()>>,
}

impl Process {
    fn spawn(size: FrameSize, accelerator: Option<&str>, replay: Vec<Input>) -> io::Result<Self> {
        let mut command = ffmpeg_command();
        command.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-xerror",
            "-fflags",
            "nobuffer+flush_packets",
            "-flags",
            "low_delay",
            "-probesize",
            "32",
            "-analyzeduration",
            "0",
            "-threads",
            "1",
            // Probing with nobuffer discards input, including the first IDR.
            "-nofind_stream_info",
        ]);
        if let Some(accelerator) = accelerator {
            command.args(["-hwaccel", accelerator]);
        }
        command.args([
            "-f",
            "h264",
            "-i",
            "pipe:0",
            "-map",
            "0:v:0",
            "-vf",
            &format!("scale={}:{}", size.width, size.height),
            "-fps_mode",
            "passthrough",
            "-threads",
            "1",
            "-flush_packets",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (sender, receiver) = mpsc::sync_channel::<Input>(INPUT_CAPACITY);
        let mut process = Self {
            child,
            input: Some(sender),
            state: Arc::default(),
            diagnostic: Arc::default(),
            workers: Vec::new(),
        };

        let state = Arc::clone(&process.state);
        process.worker("ffmpeg-stdout", move || {
            let reason = match read_frames(stdout, size, &state) {
                Ok(()) => "FFmpeg video output closed".to_owned(),
                Err(error) => format!("FFmpeg video output: {error}"),
            };
            mark_stopped(&state, reason);
        })?;
        let diagnostic = Arc::clone(&process.diagnostic);
        process.worker("ffmpeg-stderr", move || {
            for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line);
                let line = line.trim();
                if !line.is_empty() {
                    tracing::debug!(%line, "FFmpeg diagnostic");
                    *diagnostic.lock().unwrap() = line.to_owned();
                }
            }
        })?;
        let state = Arc::clone(&process.state);
        process.worker("ffmpeg-stdin", move || {
            for input in replay.into_iter().chain(receiver) {
                if let Some(timestamp_ms) = input.timestamp_ms {
                    let mut output = state.0.lock().unwrap();
                    if output.timestamps.len() == MAX_PENDING_TIMESTAMPS {
                        drop(output);
                        mark_stopped(&state, "too many H.264 access units without decoded output");
                        return;
                    }
                    output.timestamps.push_back(timestamp_ms);
                }
                if let Err(error) = stdin.write_all(&input.bytes) {
                    mark_stopped(&state, format!("FFmpeg input: {error}"));
                    return;
                }
            }
        })?;
        Ok(process)
    }

    fn worker(&mut self, name: &str, run: impl FnOnce() + Send + 'static) -> io::Result<()> {
        self.workers
            .push(thread::Builder::new().name(name.into()).spawn(run)?);
        Ok(())
    }

    fn mark_stopped(&self, reason: &str) {
        mark_stopped(&self.state, reason);
    }

    fn stop(&mut self) {
        if self.input.take().is_none() {
            return;
        }
        // Terminating the child also unblocks any outstanding pipe reads and writes.
        let _ = self.child.kill();
        let _ = self.child.wait();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.stop();
    }
}

fn mark_stopped(state: &SharedOutput, reason: impl Into<String>) {
    let mut output = state.0.lock().unwrap();
    if output.stopped.is_none() {
        output.stopped = Some(reason.into());
    }
    state.1.notify_all();
}

fn read_frames(stdout: impl Read, size: FrameSize, state: &SharedOutput) -> io::Result<()> {
    let mut stdout = BufReader::new(stdout);
    loop {
        if stdout.fill_buf()?.is_empty() {
            return Ok(());
        }
        let mut rgba = vec![0; size.bytes];
        stdout.read_exact(&mut rgba)?;
        let mut output = state.0.lock().unwrap();
        let timestamp_ms = output.timestamps.pop_front().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "decoded frame has no input timestamp",
            )
        })?;
        output.latest = Some(DecodedFrame {
            width: size.width,
            height: size.height,
            rgba,
            timestamp_ms,
        });
        output.produced_frame = true;
        state.1.notify_all();
    }
}

#[cfg(test)]
mod tests;
