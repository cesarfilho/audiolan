//! Worker serial para abrir, usar e liberar o áudio de cada chamada.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::thread;

use audiolan_net::CmdSender;

use crate::{
    AnalysisSnapshot, AudioDevice, AudioEngine, AudioState, VoiceControls, FRAME, MAX_BUFFER,
};

pub struct AudioWorker {
    requests: mpsc::Sender<StartRequest>,
    active_requests: Arc<AtomicUsize>,
}

struct StartRequest {
    sink: CmdSender,
    input: Option<AudioDevice>,
    output: Option<AudioDevice>,
    state: Arc<AudioState>,
    frames: mpsc::Receiver<Vec<u8>>,
    ready: mpsc::Sender<Result<(), String>>,
    _activity: Activity,
}

struct Activity(Arc<AtomicUsize>);

impl Drop for Activity {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

impl AudioWorker {
    pub fn new() -> Result<Self, String> {
        Self::spawn(|request| {
            let mut engine = AudioEngine::start_with_state(
                request.sink.clone(),
                request.input.as_ref(),
                request.output.as_ref(),
                request.state.clone(),
            )?;
            Ok(move |frame: &[u8]| engine.play(frame))
        })
    }

    fn spawn<Play>(
        mut open: impl FnMut(&StartRequest) -> Result<Play, String> + Send + 'static,
    ) -> Result<Self, String>
    where
        Play: FnMut(&[u8]),
    {
        let (requests, receiver) = mpsc::channel::<StartRequest>();
        thread::Builder::new()
            .name("audiolan-call-audio".into())
            .spawn(move || {
                while let Ok(request) = receiver.recv() {
                    if request.state.cancelled.load(Relaxed) {
                        continue;
                    }
                    let mut play = match open(&request) {
                        Ok(play) => play,
                        Err(error) => {
                            let _ = request.ready.send(Err(error));
                            continue;
                        }
                    };
                    if request.state.cancelled.load(Relaxed) || request.ready.send(Ok(())).is_err()
                    {
                        continue;
                    }
                    while let Ok(frame) = request.frames.recv() {
                        if request.state.cancelled.load(Relaxed) {
                            break;
                        }
                        play(&frame);
                    }
                    // Solta os streams antes de abrir os dispositivos da próxima chamada.
                }
            })
            .map_err(|error| format!("iniciar worker de áudio: {error}"))?;
        Ok(Self {
            requests,
            active_requests: Arc::default(),
        })
    }

    pub fn start(
        &self,
        sink: CmdSender,
        input: Option<AudioDevice>,
        output: Option<AudioDevice>,
    ) -> Result<CallAudio, String> {
        let state = Arc::new(AudioState::default());
        let (frames, frame_receiver) = mpsc::sync_channel(MAX_BUFFER / FRAME);
        let (ready_sender, ready) = mpsc::channel();
        self.active_requests.fetch_add(1, Relaxed);
        self.requests
            .send(StartRequest {
                sink,
                input,
                output,
                state: state.clone(),
                frames: frame_receiver,
                ready: ready_sender,
                _activity: Activity(self.active_requests.clone()),
            })
            .map_err(|_| "o worker de áudio foi interrompido".to_string())?;
        Ok(CallAudio {
            state,
            frames,
            ready,
        })
    }

    /// Indica que alguma chamada ainda está abrindo, usando ou liberando áudio.
    pub fn is_busy(&self) -> bool {
        self.active_requests.load(Relaxed) != 0
    }
}

/// A GUI lê o estado do áudio e envia frames usando operações sem espera.
pub struct CallAudio {
    state: Arc<AudioState>,
    frames: mpsc::SyncSender<Vec<u8>>,
    ready: mpsc::Receiver<Result<(), String>>,
}

impl CallAudio {
    pub fn poll_started(&self) -> Option<Result<(), String>> {
        match self.ready.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("o worker de áudio foi interrompido".into()))
            }
        }
    }

    pub fn play(&self, frame: Vec<u8>) {
        let _ = self.frames.try_send(frame);
    }

    pub fn set_muted(&self, muted: bool) {
        self.state.muted.store(muted, Relaxed);
    }

    pub fn set_mic_gain(&self, gain: f32) {
        self.state.mic_gain.store(gain.to_bits(), Relaxed);
    }

    pub fn set_out_gain(&self, gain: f32) {
        self.state.out_gain.store(gain.to_bits(), Relaxed);
    }

    pub fn set_voice_controls(&self, controls: VoiceControls) {
        self.state.voice_controls.store(controls);
    }

    pub fn analysis(&self) -> AnalysisSnapshot {
        self.state.analysis.load()
    }
}

impl Drop for CallAudio {
    fn drop(&mut self) {
        self.state.cancelled.store(true, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn cancelled_open_releases_devices_before_starting_the_next_call() {
        struct OpenStream(u8, mpsc::Sender<(u8, bool)>);

        impl Drop for OpenStream {
            fn drop(&mut self) {
                let _ = self.1.send((self.0, false));
            }
        }

        let timeout = Duration::from_secs(2);
        let (lifecycle, lifecycle_events) = mpsc::channel();
        let (unblock, blocked) = mpsc::channel();
        let (played, frames) = mpsc::channel();
        let worker = AudioWorker::spawn(move |request| {
            let id = request.input.as_ref().unwrap().id.parse::<u8>().unwrap();
            let stream = OpenStream(id, lifecycle.clone());
            lifecycle.send((id, true)).unwrap();
            if id == 1 {
                blocked.recv_timeout(timeout).unwrap();
            }
            let played = played.clone();
            Ok(move |frame: &[u8]| {
                let stream = &stream;
                played.send((stream.0, frame[0])).unwrap();
            })
        })
        .unwrap();
        let (sink, _) = CmdSender::unbounded();
        let device = |id: u8| AudioDevice {
            id: id.to_string(),
            name: id.to_string(),
            is_default: false,
        };

        let old = worker.start(sink.clone(), Some(device(1)), None).unwrap();
        assert_eq!(lifecycle_events.recv_timeout(timeout).unwrap(), (1, true));
        old.play(vec![7]);
        drop(old);
        let current = worker.start(sink, Some(device(2)), None).unwrap();
        assert!(worker.is_busy());
        assert!(current.poll_started().is_none());
        unblock.send(()).unwrap();

        assert_eq!(lifecycle_events.recv_timeout(timeout).unwrap(), (1, false));
        assert_eq!(lifecycle_events.recv_timeout(timeout).unwrap(), (2, true));
        assert!(current.ready.recv_timeout(timeout).unwrap().is_ok());
        current.play(vec![9]);
        assert_eq!(frames.recv_timeout(timeout).unwrap(), (2, 9));
        drop(current);
        assert_eq!(lifecycle_events.recv_timeout(timeout).unwrap(), (2, false));
    }
}
