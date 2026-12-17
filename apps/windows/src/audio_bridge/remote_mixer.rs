/// Lock-free per-app volume, mute, mono-sum, routing flags, and live output level shared with the 5 ms mixer thread.
struct AppMixControl {
    gain_bits: AtomicU32,
    muted: AtomicBool,
    mono_sum: AtomicBool,
    route_vmic: AtomicBool,
    route_phone: AtomicBool,
    level_bits: AtomicU32,
}

impl AppMixControl {
    fn new(gain: f32, muted: bool, mono_sum: bool, route_vmic: bool, route_phone: bool) -> Self {
        Self {
            gain_bits: AtomicU32::new(gain.clamp(0.0, 2.0).to_bits()),
            muted: AtomicBool::new(muted),
            mono_sum: AtomicBool::new(mono_sum),
            route_vmic: AtomicBool::new(route_vmic),
            route_phone: AtomicBool::new(route_phone),
            level_bits: AtomicU32::new(0.0f32.to_bits()),
        }
    }

    fn set(&self, gain: f32, muted: bool, mono_sum: bool, route_vmic: bool, route_phone: bool) {
        self.gain_bits
            .store(gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        self.muted.store(muted, Ordering::Relaxed);
        self.mono_sum.store(mono_sum, Ordering::Relaxed);
        self.route_vmic.store(route_vmic, Ordering::Relaxed);
        self.route_phone.store(route_phone, Ordering::Relaxed);
    }

    fn effective_gain(&self) -> f32 {
        if self.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            f32::from_bits(self.gain_bits.load(Ordering::Relaxed))
        }
    }

    fn is_mono_sum(&self) -> bool {
        self.mono_sum.load(Ordering::Relaxed)
    }

    fn routes(&self) -> (bool, bool) {
        (
            self.route_vmic.load(Ordering::Relaxed),
            self.route_phone.load(Ordering::Relaxed),
        )
    }

    fn set_level(&self, level: f32) {
        self.level_bits
            .store(level.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    fn level(&self) -> f32 {
        f32::from_bits(self.level_bits.load(Ordering::Relaxed))
    }
}

/// Lock-free per-peer routing and DSP controls for an incoming remote device stream.
struct RemotePeerTrackControl {
    gain_bits: AtomicU32,
    muted: AtomicBool,
    mono_sum: AtomicBool,
    monitor_enabled: AtomicBool,
    route_to_master: AtomicBool,
    route_to_remote: AtomicBool,
}

impl RemotePeerTrackControl {
    fn new_muted() -> Self {
        Self {
            gain_bits: AtomicU32::new(1.0f32.to_bits()),
            muted: AtomicBool::new(true),
            mono_sum: AtomicBool::new(false),
            monitor_enabled: AtomicBool::new(false),
            route_to_master: AtomicBool::new(false),
            route_to_remote: AtomicBool::new(false),
        }
    }

    fn set(
        &self,
        gain: f32,
        muted: bool,
        mono_sum: bool,
        monitor_enabled: bool,
        route_to_master: bool,
        route_to_remote: bool,
    ) {
        self.gain_bits
            .store(gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        self.muted.store(muted, Ordering::Relaxed);
        self.mono_sum.store(mono_sum, Ordering::Relaxed);
        self.monitor_enabled
            .store(monitor_enabled, Ordering::Relaxed);
        self.route_to_master
            .store(route_to_master, Ordering::Relaxed);
        self.route_to_remote
            .store(route_to_remote, Ordering::Relaxed);
    }

    fn snapshot(&self) -> (f32, bool, bool, bool, bool, bool) {
        (
            f32::from_bits(self.gain_bits.load(Ordering::Relaxed)),
            self.muted.load(Ordering::Relaxed),
            self.mono_sum.load(Ordering::Relaxed),
            self.monitor_enabled.load(Ordering::Relaxed),
            self.route_to_master.load(Ordering::Relaxed),
            self.route_to_remote.load(Ordering::Relaxed),
        )
    }
}

/// Lock-free master bus settings shared with the multi-peer remote mixer.
struct RemoteMasterBusControl {
    master_gain_bits: AtomicU32,
    master_muted: AtomicBool,
    master_limiter: AtomicBool,
    vmic_enabled: AtomicBool,
    remote_enabled: AtomicBool,
}

impl RemoteMasterBusControl {
    fn new() -> Self {
        Self {
            master_gain_bits: AtomicU32::new(1.0f32.to_bits()),
            master_muted: AtomicBool::new(false),
            master_limiter: AtomicBool::new(true),
            vmic_enabled: AtomicBool::new(true),
            remote_enabled: AtomicBool::new(true),
        }
    }

    fn sync(&self, ui: &MediaUiState) {
        let master_gain = (f32::from(ui.master_bus.gain) / 100.0).clamp(0.0, 2.0);
        self.master_gain_bits
            .store(master_gain.to_bits(), Ordering::Relaxed);
        self.master_muted
            .store(ui.master_bus.muted, Ordering::Relaxed);
        self.master_limiter
            .store(ui.master_bus.limiter_enabled, Ordering::Relaxed);
        self.vmic_enabled.store(
            ui.vmic_enabled && ui.master_bus.local_enabled,
            Ordering::Relaxed,
        );
        self.remote_enabled
            .store(ui.master_bus.remote_enabled, Ordering::Relaxed);
    }

    fn snapshot(&self) -> (f32, bool, bool, bool, bool) {
        (
            f32::from_bits(self.master_gain_bits.load(Ordering::Relaxed)),
            self.master_muted.load(Ordering::Relaxed),
            self.master_limiter.load(Ordering::Relaxed),
            self.vmic_enabled.load(Ordering::Relaxed),
            self.remote_enabled.load(Ordering::Relaxed),
        )
    }
}

struct RemotePeerEntry {
    channel: Arc<RemoteMixChannel>,
    control: Arc<RemotePeerTrackControl>,
}

/// Multi-device remote audio mixer giving every connected peer an isolated 200 ms ring buffer
/// and independent gain/mute/solo/monitor/master routing so N peers sum cleanly on one 5 ms clock.
struct RemotePeerMixer {
    peers: RwLock<HashMap<String, Arc<RemotePeerEntry>>>,
    master: RemoteMasterBusControl,
}

impl RemotePeerMixer {
    fn new() -> Self {
        Self {
            peers: RwLock::new(HashMap::new()),
            master: RemoteMasterBusControl::new(),
        }
    }

    fn get_or_insert_peer(&self, peer_device_id: &str) -> Option<Arc<RemotePeerEntry>> {
        if let Ok(read) = self.peers.read()
            && let Some(entry) = read.get(peer_device_id)
        {
            return Some(Arc::clone(entry));
        }
        let mut write = self.peers.write().ok()?;
        let entry = write.entry(peer_device_id.to_string()).or_insert_with(|| {
            Arc::new(RemotePeerEntry {
                channel: Arc::new(RemoteMixChannel::new()),
                control: Arc::new(RemotePeerTrackControl::new_muted()),
            })
        });
        Some(Arc::clone(entry))
    }

    fn push_peer_samples(&self, peer_device_id: &str, samples: &[f32]) -> bool {
        let Some(entry) = self.get_or_insert_peer(peer_device_id) else {
            return false;
        };
        entry.channel.push(samples)
    }

    fn sync_from_ui(&self, ui: &MediaUiState) {
        self.master.sync(ui);
        let any_solo = ui.any_solo();
        let mut seen_peers: HashSet<String> = HashSet::new();

        for track in &ui.mixer_tracks {
            if track.kind != AudioSourceKind::PhoneMicrophone {
                continue;
            }
            let peer_id = track
                .source_id
                .strip_suffix("-mic")
                .unwrap_or(&track.source_id);
            seen_peers.insert(peer_id.to_string());
            if let Some(entry) = self.get_or_insert_peer(peer_id) {
                let eff_muted = track.muted || (any_solo && !track.solo);
                let gain = (f32::from(track.gain) / 100.0).clamp(0.0, 2.0);
                let mono_sum = track.channel_mode == ChannelMode::MonoSum;
                let monitor_on = track.monitoring && !eff_muted;
                let master_on = track.route.feeds_virtual_mic() && !eff_muted;
                let remote_on = track.route.feeds_phone_output() && !eff_muted;
                entry
                    .control
                    .set(gain, eff_muted, mono_sum, monitor_on, master_on, remote_on);
                let local_denoise = if ui.force_controller_denoise {
                    track.denoise.as_u8()
                } else {
                    0
                };
                entry.channel.set_local_denoise_level(local_denoise);
            }
        }

        if let Ok(read) = self.peers.read() {
            for (peer_id, entry) in read.iter() {
                if !seen_peers.contains(peer_id) {
                    entry.control.set(1.0, true, false, false, false, false);
                    entry.channel.set_local_denoise_level(0);
                }
            }
        }
    }

    fn drain_reset_all(&self) {
        if let Ok(read) = self.peers.read() {
            for entry in read.values() {
                entry.channel.drain_reset();
            }
        }
    }

    fn debug_stats(&self) -> RemoteMixDebugStats {
        let mut agg = RemoteMixDebugStats::default();
        if let Ok(read) = self.peers.read() {
            for entry in read.values() {
                let s = entry.channel.debug_stats();
                agg.fill_ms = agg.fill_ms.max(s.fill_ms);
                agg.underruns = agg.underruns.saturating_add(s.underruns);
                agg.trims = agg.trims.saturating_add(s.trims);
                agg.overflows = agg.overflows.saturating_add(s.overflows);
            }
        }
        agg
    }

    /// Pulls one 5 ms frame from EVERY active remote peer and sums them simultaneously into
    /// `dst_master`, `dst_monitor`, and per-peer `dst_remote_peers` (for mix-minus forwarding
    /// from Device A → Device B) according to each peer's independent fader/mute/routing.
    fn mix_all_peers_into(
        &self,
        dst_master: &mut [f32],
        dst_monitor: &mut [f32],
        dst_remote_peers: &mut Vec<(String, Vec<f32>)>,
        states: &mut HashMap<String, RemoteMixConsumerState>,
    ) -> (bool, bool) {
        dst_remote_peers.clear();
        let snapshot: Vec<(String, Arc<RemotePeerEntry>)> = match self.peers.read() {
            Ok(read) => read
                .iter()
                .map(|(k, v)| (k.clone(), Arc::clone(v)))
                .collect(),
            Err(_) => return (false, false),
        };
        if snapshot.is_empty() {
            return (false, false);
        }

        let (_, master_muted, _, vmic_enabled, remote_enabled) = self.master.snapshot();
        let mut any_master = false;
        let mut any_monitor = false;
        let mut peer_buf = [0.0f32; FRAME_SAMPLES_INTERLEAVED];

        for (peer_id, entry) in snapshot {
            peer_buf.fill(0.0);
            let state = states.entry(peer_id.clone()).or_default();
            if !entry.channel.mix_next_frame(&mut peer_buf, state) {
                continue;
            }
            let local_denoise = DenoiseMode::from_u8(entry.channel.local_denoise_level());
            if local_denoise != DenoiseMode::Off {
                state.denoiser.set_mode(local_denoise);
                state.denoiser.process_interleaved(&mut peer_buf);
            }
            if master_muted {
                continue;
            }
            let (gain, muted, mono_sum, monitor_on, master_on, remote_on) =
                entry.control.snapshot();
            if muted || gain <= 0.0 {
                continue;
            }
            if monitor_on {
                accumulate_frame(dst_monitor, &peer_buf, gain, mono_sum);
                any_monitor = true;
            }
            if master_on && vmic_enabled {
                accumulate_frame(dst_master, &peer_buf, gain, mono_sum);
                any_master = true;
            }
            if remote_on && remote_enabled {
                let mut scaled = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
                accumulate_frame(&mut scaled, &peer_buf, gain, mono_sum);
                dst_remote_peers.push((peer_id, scaled));
            }
        }

        (any_master, any_monitor)
    }
}

type MasterSinkList = Arc<Mutex<Vec<(String, Arc<WasapiAudioPlayback>)>>>;
type QuicOutboundList = Arc<Mutex<Vec<(String, SocketAddr, SyncSender<Vec<f32>>)>>>;

/// Lock-free diagnostic counters for the remote-to-local mixer resync buffer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct RemoteMixDebugStats {
    fill_ms: u32,
    underruns: u64,
    trims: u64,
    overflows: u64,
}

/// Consumer-side smoothing state kept exclusively on the mixer thread.
struct RemoteMixConsumerState {
    buffering: bool,
    last_output: [f32; 2],
    consecutive_empty: usize,
    fade_in_active: bool,
    fade_in_pos: usize,
    crossfade_tail: Vec<f32>,
    crossfade_pos: usize,
    denoiser: VoiceDenoiser,
}

impl Default for RemoteMixConsumerState {
    fn default() -> Self {
        Self {
            buffering: true,
            last_output: [0.0; 2],
            consecutive_empty: 0,
            fade_in_active: false,
            fade_in_pos: 0,
            crossfade_tail: Vec::with_capacity(REMOTE_MIX_CROSSFADE_SAMPLES),
            crossfade_pos: 0,
            denoiser: VoiceDenoiser::new(DEFAULT_SAMPLE_RATE_HZ, DEFAULT_CHANNELS),
        }
    }
}

/// Lock-free SPSC sample ring buffer bridging asynchronous remote QUIC audio frames into the
/// local 1.0x mixer clock. Producer and consumer hold separate mutexes so the QUIC receive task
/// and the mixer thread never contend with each other.
struct RemoteMixChannel {
    producer: Mutex<Producer<f32>>,
    consumer: Mutex<Consumer<f32>>,
    fill_ms: AtomicU32,
    underruns: AtomicU64,
    trims: AtomicU64,
    overflows: AtomicU64,
    local_denoise_level: AtomicU8,
}

impl RemoteMixChannel {
    fn new() -> Self {
        let (producer, consumer) = RingBuffer::<f32>::new(REMOTE_MIX_RING_SAMPLES);
        Self {
            producer: Mutex::new(producer),
            consumer: Mutex::new(consumer),
            fill_ms: AtomicU32::new(0),
            underruns: AtomicU64::new(0),
            trims: AtomicU64::new(0),
            overflows: AtomicU64::new(0),
            local_denoise_level: AtomicU8::new(0),
        }
    }

    fn set_local_denoise_level(&self, level: u8) {
        self.local_denoise_level
            .store(DenoiseMode::from_u8(level).as_u8(), Ordering::Relaxed);
    }

    fn local_denoise_level(&self) -> u8 {
        self.local_denoise_level.load(Ordering::Relaxed)
    }

    fn push(&self, samples: &[f32]) -> bool {
        let Ok(mut prod) = self.producer.lock() else {
            return false;
        };
        // Never write a partial frame or split an L/R stereo pair on overflow.
        if prod.slots() < samples.len() {
            self.overflows.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        for &s in samples {
            if prod.push(s).is_err() {
                self.overflows.fetch_add(1, Ordering::Relaxed);
                return false;
            }
        }
        true
    }

    /// Discards any stale samples before a freshly started mixer thread begins pre-buffering.
    fn drain_reset(&self) {
        if let Ok(mut cons) = self.consumer.lock() {
            while cons.pop().is_ok() {}
        }
        self.fill_ms.store(0, Ordering::Relaxed);
    }

    /// Sums one 5 ms stereo frame from the lock-free ring buffer into `dst`, applying:
    /// - 20 ms pre-buffer hysteresis to absorb cross-PC clock differences & jitter,
    /// - 2 ms linear crossfade when trimming high-water clock drift,
    /// - smooth exponential fade-out on underrun and 2 ms fade-in on recovery.
    fn mix_next_frame(&self, dst: &mut [f32], state: &mut RemoteMixConsumerState) -> bool {
        let Ok(mut cons) = self.consumer.lock() else {
            return false;
        };
        let channels = usize::from(DEFAULT_CHANNELS);

        // Trim high-water clock drift with a 2 ms crossfade tail instead of a hard cut.
        let current_slots = cons.slots();
        if current_slots > REMOTE_MIX_HIGH_WATER_SAMPLES {
            state.crossfade_tail.clear();
            for _ in 0..REMOTE_MIX_CROSSFADE_SAMPLES {
                match cons.pop() {
                    Ok(s) => state.crossfade_tail.push(s),
                    Err(_) => break,
                }
            }
            state.crossfade_pos = 0;
            let remaining = cons.slots();
            if remaining > REMOTE_MIX_TRIM_TARGET_SAMPLES {
                let excess = (remaining - REMOTE_MIX_TRIM_TARGET_SAMPLES) & !1;
                for _ in 0..excess {
                    let _ = cons.pop();
                }
            }
            self.trims.fetch_add(1, Ordering::Relaxed);
        }

        let fill_ms = (cons.slots() / REMOTE_MIX_SAMPLES_PER_MS.max(1)) as u32;
        self.fill_ms.store(fill_ms, Ordering::Relaxed);

        if state.buffering {
            if cons.slots() >= REMOTE_MIX_PREBUFFER_SAMPLES {
                state.buffering = false;
                state.consecutive_empty = 0;
                state.fade_in_active = true;
                state.fade_in_pos = 0;
            } else {
                return false;
            }
        }

        let mut had_underrun = false;
        for (idx, out) in dst.iter_mut().enumerate() {
            let ch = idx % channels;
            let sample = match cons.pop() {
                Ok(mut s) => {
                    state.consecutive_empty = 0;
                    if state.crossfade_pos < state.crossfade_tail.len() {
                        let denom = (state.crossfade_tail.len() / channels).max(1) as f32;
                        let t = ((state.crossfade_pos / channels) as f32 / denom).clamp(0.0, 1.0);
                        s = state.crossfade_tail[state.crossfade_pos] * (1.0 - t) + s * t;
                        state.crossfade_pos += 1;
                        if state.crossfade_pos >= state.crossfade_tail.len() {
                            state.crossfade_tail.clear();
                            state.crossfade_pos = 0;
                        }
                    }
                    if state.fade_in_active {
                        let denom = (REMOTE_MIX_CROSSFADE_SAMPLES / channels).max(1) as f32;
                        let t = ((state.fade_in_pos / channels) as f32 / denom).clamp(0.0, 1.0);
                        s *= t;
                        state.fade_in_pos += 1;
                        if state.fade_in_pos >= REMOTE_MIX_CROSSFADE_SAMPLES {
                            state.fade_in_active = false;
                            state.fade_in_pos = 0;
                        }
                    }
                    state.last_output[ch] = s;
                    s
                }
                Err(_) => {
                    had_underrun = true;
                    state.consecutive_empty += 1;
                    state.last_output[ch] *= 0.92;
                    if state.last_output[ch].abs() < 1e-5 {
                        state.last_output[ch] = 0.0;
                    }
                    state.last_output[ch]
                }
            };
            *out += sample;
        }

        if had_underrun {
            self.underruns.fetch_add(1, Ordering::Relaxed);
        }
        if state.consecutive_empty >= FRAME_SAMPLES_INTERLEAVED {
            state.buffering = true;
            state.consecutive_empty = 0;
        }
        true
    }

    fn debug_stats(&self) -> RemoteMixDebugStats {
        RemoteMixDebugStats {
            fill_ms: self.fill_ms.load(Ordering::Relaxed),
            underruns: self.underruns.load(Ordering::Relaxed),
            trims: self.trims.load(Ordering::Relaxed),
            overflows: self.overflows.load(Ordering::Relaxed),
        }
    }
}

/// Peer-tagged playback sink pushing every remote sender into its own isolated ring buffer
/// inside `RemotePeerMixer` so concurrent devices mix cleanly on one 5 ms clock.
struct CompositeRemoteSink {
    monitor_sink: Option<Arc<WasapiAudioPlayback>>,
    remote_peer_mixer: Arc<RemotePeerMixer>,
}

impl AudioPlaybackSink for CompositeRemoteSink {
    fn push_interleaved_stereo(&self, samples: &[f32]) -> bool {
        self.remote_peer_mixer
            .push_peer_samples("default-remote", samples)
    }

    fn push_peer_interleaved_stereo(&self, peer_device_id: &str, samples: &[f32]) -> bool {
        self.remote_peer_mixer
            .push_peer_samples(peer_device_id, samples)
    }

    fn set_gain(&self, gain: f32) {
        if let Some(monitor) = self.monitor_sink.as_ref() {
            monitor.set_gain(gain);
        }
    }

    fn set_muted(&self, muted: bool) {
        if let Some(monitor) = self.monitor_sink.as_ref() {
            monitor.set_muted(muted);
        }
    }
}

/// Standalone 5 ms multi-peer remote mixer clock used whenever local Windows app capture
/// (`ActiveMultiAppMixer`) is idle, so multiple remote devices still sum simultaneously
/// to local outputs AND forward mix-minus audio to other paired output devices (Device A → B).
fn run_standalone_remote_mixer(
    remote_peer_mixer: Arc<RemotePeerMixer>,
    monitor_sink: Option<Arc<WasapiAudioPlayback>>,
    master_sinks_slot: MasterSinkList,
    native_vmic_sink: NativeVmicSlot,
    quic_tx_slots: QuicOutboundList,
    mixer_active: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
) {
    let frame_step = Duration::from_millis(u64::from(PCM_FRAME_DURATION_MS));
    let mut next_emit = Instant::now() + frame_step;
    let mut states: HashMap<String, RemoteMixConsumerState> = HashMap::new();
    let mut mixed_master = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
    let mut mixed_monitor = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
    let mut remote_peer_frames: Vec<(String, Vec<f32>)> = Vec::new();

    while !stop_flag.load(Ordering::Acquire) {
        if mixer_active.load(Ordering::Acquire) {
            states.clear();
            thread::sleep(Duration::from_millis(10));
            next_emit = Instant::now() + frame_step;
            continue;
        }

        let now = Instant::now();
        if next_emit > now {
            thread::sleep(next_emit.saturating_duration_since(now));
        }
        let now = Instant::now();
        let mut ticks = 0u32;
        while next_emit <= now && ticks < 2 {
            next_emit += frame_step;
            ticks += 1;

            if mixer_active.load(Ordering::Acquire) {
                break;
            }

            mixed_master.fill(0.0);
            mixed_monitor.fill(0.0);
            let (any_master, any_monitor) = remote_peer_mixer.mix_all_peers_into(
                &mut mixed_master,
                &mut mixed_monitor,
                &mut remote_peer_frames,
                &mut states,
            );

            let (master_gain, master_muted, limiter_enabled, vmic_enabled, remote_enabled) =
                remote_peer_mixer.master.snapshot();

            if any_monitor
                && !master_muted
                && let Some(monitor) = monitor_sink.as_ref()
            {
                apply_master_bus_dsp(&mut mixed_monitor, 1.0, false, true);
                monitor.push_interleaved_stereo(&mixed_monitor);
            }
            if any_master && vmic_enabled && !master_muted {
                let has_wasapi = master_sinks_slot
                    .try_lock()
                    .map(|g| !g.is_empty())
                    .unwrap_or(false);
                let has_native = native_vmic_sink
                    .try_lock()
                    .map(|g| g.is_some())
                    .unwrap_or(false);
                if has_wasapi || has_native {
                    apply_master_bus_dsp(&mut mixed_master, master_gain, false, limiter_enabled);
                    if let Ok(guard) = master_sinks_slot.try_lock() {
                        for (_, master_sink) in guard.iter() {
                            master_sink.push_interleaved_stereo(&mixed_master);
                        }
                    }
                    if let Ok(guard) = native_vmic_sink.try_lock()
                        && let Some(native_sink) = guard.as_ref()
                    {
                        native_sink.push_interleaved_stereo(&mixed_master);
                    }
                }
            }
            if !remote_peer_frames.is_empty()
                && remote_enabled
                && !master_muted
                && let Ok(guard) = quic_tx_slots.try_lock()
            {
                for (target_dev_id, _, tx) in guard.iter() {
                    let mut out = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
                    let mut has_signal = false;
                    for (src_peer_id, frame) in &remote_peer_frames {
                        if src_peer_id == target_dev_id {
                            continue; // Mix-minus: never echo a device's own mic back to itself.
                        }
                        for (d, &s) in out.iter_mut().zip(frame.iter()) {
                            *d += s;
                        }
                        has_signal = true;
                    }
                    if has_signal {
                        apply_master_bus_dsp(&mut out, master_gain, false, limiter_enabled);
                        let _ = tx.try_send(out);
                    }
                }
            }
        }
        if now.saturating_duration_since(next_emit) > Duration::from_millis(60) {
            next_emit = now + frame_step;
        }
    }
}

