/// Lock-free master bus DSP controls shared with the 5 ms multi-app mixer thread.
struct MasterMixControl {
    gain_bits: AtomicU32,
    muted: AtomicBool,
    limiter_enabled: AtomicBool,
    vmic_enabled: AtomicBool,
    local_enabled: AtomicBool,
    remote_enabled: AtomicBool,
}

impl MasterMixControl {
    fn from_ui(ui: &MediaUiState) -> Self {
        let ctrl = Self {
            gain_bits: AtomicU32::new(1.0f32.to_bits()),
            muted: AtomicBool::new(false),
            limiter_enabled: AtomicBool::new(true),
            vmic_enabled: AtomicBool::new(true),
            local_enabled: AtomicBool::new(true),
            remote_enabled: AtomicBool::new(false),
        };
        ctrl.sync(ui);
        ctrl
    }

    fn sync(&self, ui: &MediaUiState) {
        let gain = (f32::from(ui.master_bus.gain) / 100.0).clamp(0.0, 2.0);
        self.gain_bits.store(gain.to_bits(), Ordering::Relaxed);
        self.muted.store(ui.master_bus.muted, Ordering::Relaxed);
        self.limiter_enabled
            .store(ui.master_bus.limiter_enabled, Ordering::Relaxed);
        self.vmic_enabled.store(ui.vmic_enabled, Ordering::Relaxed);
        self.local_enabled
            .store(ui.master_bus.local_enabled, Ordering::Relaxed);
        self.remote_enabled
            .store(ui.master_bus.remote_enabled, Ordering::Relaxed);
    }

    fn snapshot(&self) -> (f32, bool, bool, bool, bool, bool) {
        (
            f32::from_bits(self.gain_bits.load(Ordering::Relaxed)),
            self.muted.load(Ordering::Relaxed),
            self.limiter_enabled.load(Ordering::Relaxed),
            self.vmic_enabled.load(Ordering::Relaxed),
            self.local_enabled.load(Ordering::Relaxed),
            self.remote_enabled.load(Ordering::Relaxed),
        )
    }
}

struct ActiveMultiAppMixer {
    stop_flag: Arc<AtomicBool>,
    captures: Vec<WasapiLoopbackCapture>,
    controls: HashMap<String, Arc<AppMixControl>>,
    master_control: Arc<MasterMixControl>,
    mixer_frames_out: Arc<AtomicU64>,
    worker: Option<JoinHandle<()>>,
}

impl ActiveMultiAppMixer {
    /// Starts the live multi-app mixer driven by a single 1.0x master clock (VoiceMeeter-style)
    /// so multiple apps + optional 440 Hz test tone always sum at exact 48 kHz without ever
    /// overflowing output sinks.
    #[allow(clippy::too_many_arguments)]
    fn start(
        targets: &[AudioCaptureTarget],
        ui: &MediaUiState,
        quic_tx_slots: QuicOutboundList,
        master_sinks_slot: MasterSinkList,
        native_vmic_sink: NativeVmicSlot,
        monitor_sink: Option<Arc<WasapiAudioPlayback>>,
        remote_peer_mixer: Arc<RemotePeerMixer>,
        test_tone_enabled: Arc<AtomicBool>,
        ping_trigger: Arc<AtomicBool>,
        outbound_denoise_level: Arc<AtomicU8>,
    ) -> Result<Self, String> {
        let mut captures = Vec::with_capacity(targets.len());
        let mut channel_controls = Vec::with_capacity(targets.len());
        let mut controls = HashMap::with_capacity(targets.len());
        let (merged_tx, merged_rx) =
            mpsc::sync_channel::<(usize, Vec<f32>)>(MIXED_FRAME_QUEUE_CAPACITY * 2);
        let mut last_err = None;

        for target in targets {
            let source_id = match target {
                AudioCaptureTarget::Application { pid, .. } => format!("app-{pid}"),
                AudioCaptureTarget::SystemExcludingSelf => "system".into(),
            };
            let any_solo = ui.any_solo();
            let (init_gain, init_muted, init_mono, init_vmic, init_phone) = ui
                .track(&source_id)
                .map(|t| {
                    (
                        f32::from(t.gain) / 100.0,
                        t.muted || (any_solo && !t.solo),
                        t.channel_mode == ChannelMode::MonoSum,
                        t.route.feeds_virtual_mic(),
                        t.route.feeds_phone_output(),
                    )
                })
                .unwrap_or((1.0, false, false, true, true));
            let channel_id = channel_controls.len();
            match WasapiLoopbackCapture::start_for_target_tagged(
                target.clone(),
                channel_id,
                merged_tx.clone(),
            ) {
                Ok(cap) => {
                    let ctrl = Arc::new(AppMixControl::new(
                        init_gain, init_muted, init_mono, init_vmic, init_phone,
                    ));
                    captures.push(cap);
                    channel_controls.push(Arc::clone(&ctrl));
                    controls.insert(source_id, ctrl);
                }
                Err(err) => {
                    last_err = Some(err.to_string());
                }
            }
        }
        drop(merged_tx);

        if captures.is_empty() {
            return Err(last_err.unwrap_or_else(|| "无法启动所选应用的音频采集".into()));
        }

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_worker = Arc::clone(&stop_flag);
        let master_control = Arc::new(MasterMixControl::from_ui(ui));
        let master_for_worker = Arc::clone(&master_control);
        let mixer_frames_out = Arc::new(AtomicU64::new(0));
        let frames_out_for_worker = Arc::clone(&mixer_frames_out);

        let worker = thread::Builder::new()
            .name("airrelay-app-mixer".into())
            .spawn(move || {
                run_multi_app_mixer(
                    merged_rx,
                    channel_controls,
                    master_for_worker,
                    quic_tx_slots,
                    master_sinks_slot,
                    native_vmic_sink,
                    monitor_sink,
                    remote_peer_mixer,
                    test_tone_enabled,
                    ping_trigger,
                    outbound_denoise_level,
                    frames_out_for_worker,
                    stop_for_worker,
                );
            })
            .map_err(|err| err.to_string())?;

        Ok(Self {
            stop_flag,
            captures,
            controls,
            master_control,
            mixer_frames_out,
            worker: Some(worker),
        })
    }

    fn debug_totals(&self) -> (u64, u64, u64, u64) {
        let mut cap_frames = 0u64;
        let mut cap_disc = 0u64;
        let mut cap_drop = 0u64;
        for cap in &self.captures {
            let s = cap.debug_stats();
            cap_frames += s.frames_sent;
            cap_disc += s.discontinuities;
            cap_drop += s.dropped_frames;
        }
        (
            cap_frames,
            cap_disc,
            cap_drop,
            self.mixer_frames_out.load(Ordering::Relaxed),
        )
    }

    fn sync_controls(&self, ui: &MediaUiState) {
        let any_solo = ui.any_solo();
        for (source_id, ctrl) in &self.controls {
            if let Some(track) = ui.track(source_id) {
                let eff_muted = track.muted || (any_solo && !track.solo);
                ctrl.set(
                    f32::from(track.gain) / 100.0,
                    eff_muted,
                    track.channel_mode == ChannelMode::MonoSum,
                    track.route.feeds_virtual_mic(),
                    track.route.feeds_phone_output(),
                );
            }
        }
        self.master_control.sync(ui);
    }

    fn level_for(&self, source_id: &str) -> Option<f32> {
        self.controls.get(source_id).map(|ctrl| ctrl.level())
    }

    fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        for cap in &mut self.captures {
            cap.stop();
        }
        self.captures.clear();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ActiveMultiAppMixer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_multi_app_mixer(
    merged_rx: Receiver<(usize, Vec<f32>)>,
    channel_controls: Vec<Arc<AppMixControl>>,
    master_control: Arc<MasterMixControl>,
    quic_tx_slots: QuicOutboundList,
    master_sinks_slot: MasterSinkList,
    native_vmic_sink: NativeVmicSlot,
    monitor_sink: Option<Arc<WasapiAudioPlayback>>,
    remote_peer_mixer: Arc<RemotePeerMixer>,
    test_tone_enabled: Arc<AtomicBool>,
    ping_trigger: Arc<AtomicBool>,
    outbound_denoise_level: Arc<AtomicU8>,
    mixer_frames_out: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
) {
    let channel_count = channel_controls.len();
    let mut queues: Vec<VecDeque<Vec<f32>>> = (0..channel_count)
        .map(|_| VecDeque::with_capacity(MAX_CHANNEL_QUEUE_FRAMES + 2))
        .collect();
    let mut channel_primed = vec![false; channel_count];
    let mut channel_last_sample = vec![[0.0f32; 2]; channel_count];
    let mut remote_mix_states: HashMap<String, RemoteMixConsumerState> = HashMap::new();
    let mut outbound_denoiser = VoiceDenoiser::new(DEFAULT_SAMPLE_RATE_HZ, DEFAULT_CHANNELS);
    let ping_chirp = generate_acoustic_ping_chirp();
    let mut ping_cursor: Option<usize> = None;
    let mut burst_peaks = vec![0.0f32; channel_count];
    let mut received_flags = vec![false; channel_count];

    let frame_step = Duration::from_millis(u64::from(PCM_FRAME_DURATION_MS));
    let mut next_emit = Instant::now() + frame_step;
    let mut tone_phase = 0.0f32;
    let tone_step = TAU * 440.0 / 48_000.0;

    while !stop_flag.load(Ordering::Acquire) {
        burst_peaks.fill(0.0);
        received_flags.fill(false);

        // Wait until either a capture frame arrives OR the next 5.000 ms master clock tick.
        let wait_dur = next_emit.saturating_duration_since(Instant::now());
        match merged_rx.recv_timeout(wait_dur) {
            Ok((idx, frame)) => {
                if idx < channel_count {
                    let (l, r) = compute_stereo_levels(&frame, DEFAULT_CHANNELS);
                    burst_peaks[idx] = burst_peaks[idx].max(l.max(r));
                    received_flags[idx] = true;
                    if queues[idx].len() >= MAX_CHANNEL_QUEUE_FRAMES {
                        queues[idx].pop_front();
                    }
                    queues[idx].push_back(frame);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        // Drain any other frames that arrived in the same WASAPI packet burst.
        while let Ok((idx, frame)) = merged_rx.try_recv() {
            if idx < channel_count {
                let (l, r) = compute_stereo_levels(&frame, DEFAULT_CHANNELS);
                burst_peaks[idx] = burst_peaks[idx].max(l.max(r));
                received_flags[idx] = true;
                if queues[idx].len() >= MAX_CHANNEL_QUEUE_FRAMES {
                    queues[idx].pop_front();
                }
                queues[idx].push_back(frame);
            }
        }

        for (idx, ctrl) in channel_controls.iter().enumerate() {
            let prev = ctrl.level();
            let next_level = if received_flags[idx] {
                burst_peaks[idx].max(prev * METER_RELEASE_DECAY_PER_TICK)
            } else {
                prev * METER_RELEASE_DECAY_PER_TICK
            };
            ctrl.set_level(if next_level < METER_SILENCE_FLOOR {
                0.0
            } else {
                next_level.clamp(0.0, 1.0)
            });
        }

        // Emit at exact 1.0x master clock rate (200 frames/sec = 1 frame per 5 ms),
        // regardless of how many apps or test tones are active simultaneously.
        let now = Instant::now();
        let mut emitted_this_wake = 0usize;
        while now >= next_emit && emitted_this_wake < MAX_CHANNEL_QUEUE_FRAMES {
            next_emit += frame_step;
            emitted_this_wake += 1;

            let tone_on = test_tone_enabled.load(Ordering::Relaxed);
            let mut mixed_vmic = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
            let mut mixed_phone = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
            let mut any_vmic = false;
            let mut any_phone = false;

            for (idx, ctrl) in channel_controls.iter().enumerate() {
                if !channel_primed[idx] && queues[idx].len() >= 2 {
                    channel_primed[idx] = true;
                }
                if channel_primed[idx] {
                    if let Some(frame) = queues[idx].pop_front() {
                        if frame.len() >= 2 {
                            channel_last_sample[idx] =
                                [frame[frame.len() - 2], frame[frame.len() - 1]];
                        }
                        let gain = ctrl.effective_gain();
                        let (to_vmic, to_phone) = ctrl.routes();
                        if gain > 0.0 && (to_vmic || to_phone) {
                            let mono_sum = ctrl.is_mono_sum();
                            if to_vmic {
                                any_vmic = true;
                                accumulate_frame(&mut mixed_vmic, &frame, gain, mono_sum);
                            }
                            if to_phone {
                                any_phone = true;
                                accumulate_frame(&mut mixed_phone, &frame, gain, mono_sum);
                            }
                        }
                    } else {
                        // Brief WASAPI burst gap: smoothly decay the trailing sample instead of
                        // injecting a hard zero step click, then re-prime to 2 frames (10 ms).
                        channel_primed[idx] = false;
                        let last = &mut channel_last_sample[idx];
                        if last[0].abs() >= 1e-5 || last[1].abs() >= 1e-5 {
                            let gain = ctrl.effective_gain();
                            let (to_vmic, to_phone) = ctrl.routes();
                            if gain > 0.0 && (to_vmic || to_phone) {
                                let mono_sum = ctrl.is_mono_sum();
                                for i in 0..PCM_SAMPLES_PER_CHANNEL {
                                    last[0] *= 0.92;
                                    last[1] *= 0.92;
                                    let (sl, sr) = if mono_sum {
                                        let m = (last[0] + last[1]) * 0.5 * gain;
                                        (m, m)
                                    } else {
                                        (last[0] * gain, last[1] * gain)
                                    };
                                    if to_vmic {
                                        any_vmic = true;
                                        mixed_vmic[i * 2] += sl;
                                        mixed_vmic[i * 2 + 1] += sr;
                                    }
                                    if to_phone {
                                        any_phone = true;
                                        mixed_phone[i * 2] += sl;
                                        mixed_phone[i * 2 + 1] += sr;
                                    }
                                }
                            }
                            *last = [0.0, 0.0];
                        }
                    }
                }
            }

            // Sum one 5 ms frame from EVERY active remote peer's independent ring buffer.
            let mut mixed_remote_monitor = [0.0f32; FRAME_SAMPLES_INTERLEAVED];
            let mut remote_peer_frames: Vec<(String, Vec<f32>)> = Vec::new();
            let (any_remote_master, any_remote_monitor) = remote_peer_mixer.mix_all_peers_into(
                &mut mixed_vmic,
                &mut mixed_remote_monitor,
                &mut remote_peer_frames,
                &mut remote_mix_states,
            );
            if any_remote_master {
                any_vmic = true;
            }
            if any_remote_monitor
                && !master_control.snapshot().1
                && let Some(monitor) = monitor_sink.as_ref()
            {
                apply_master_bus_dsp(&mut mixed_remote_monitor, 1.0, false, true);
                monitor.push_interleaved_stereo(&mixed_remote_monitor);
            }

            if tone_on {
                any_vmic = true;
                any_phone = true;
                for i in 0..PCM_SAMPLES_PER_CHANNEL {
                    let s = tone_phase.sin() * 0.22;
                    tone_phase = (tone_phase + tone_step) % TAU;
                    mixed_vmic[i * 2] += s;
                    mixed_vmic[i * 2 + 1] += s;
                    mixed_phone[i * 2] += s;
                    mixed_phone[i * 2 + 1] += s;
                }
            }

            // Inject the 20 ms acoustic calibration chirp ONLY into the outbound remote stream
            // (`mixed_phone`), never into local speakers, so the local mic only hears the echo.
            if ping_trigger.swap(false, Ordering::AcqRel) {
                ping_cursor = Some(0);
            }
            if let Some(cursor) = ping_cursor {
                any_phone = true;
                let remaining = ping_chirp.len().saturating_sub(cursor);
                let count = remaining.min(PCM_SAMPLES_PER_CHANNEL);
                for i in 0..count {
                    let s = ping_chirp[cursor + i];
                    mixed_phone[i * 2] += s;
                    mixed_phone[i * 2 + 1] += s;
                }
                let next_cursor = cursor + count;
                ping_cursor = if next_cursor >= ping_chirp.len() {
                    None
                } else {
                    Some(next_cursor)
                };
            }

            if any_vmic || any_phone || !remote_peer_frames.is_empty() {
                mixer_frames_out.fetch_add(1, Ordering::Relaxed);
                let (
                    master_gain,
                    master_muted,
                    limiter_enabled,
                    vmic_enabled,
                    local_enabled,
                    remote_enabled,
                ) = master_control.snapshot();

                if any_vmic && vmic_enabled && local_enabled && !master_muted {
                    apply_master_bus_dsp(&mut mixed_vmic, master_gain, false, limiter_enabled);
                    if let Ok(guard) = master_sinks_slot.try_lock() {
                        for (_, sink) in guard.iter() {
                            sink.push_interleaved_stereo(&mixed_vmic);
                        }
                    }
                    if let Ok(guard) = native_vmic_sink.try_lock()
                        && let Some(native_sink) = guard.as_ref()
                    {
                        native_sink.push_interleaved_stereo(&mixed_vmic);
                    }
                }

                if (any_phone || !remote_peer_frames.is_empty()) && remote_enabled && !master_muted
                {
                    if any_phone {
                        let outbound_mode =
                            DenoiseMode::from_u8(outbound_denoise_level.load(Ordering::Relaxed));
                        outbound_denoiser.set_mode(outbound_mode);
                        outbound_denoiser.process_interleaved(&mut mixed_phone);
                    }
                    if let Ok(guard) = quic_tx_slots.try_lock() {
                        for (target_dev_id, _, tx) in guard.iter() {
                            let mut out = if any_phone {
                                mixed_phone.clone()
                            } else {
                                vec![0.0f32; FRAME_SAMPLES_INTERLEAVED]
                            };
                            let mut has_signal = any_phone;
                            for (src_peer_id, frame) in &remote_peer_frames {
                                if src_peer_id == target_dev_id {
                                    continue; // Mix-minus: exclude target's own mic.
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
            }
        }
        // Prevent runaway catch-up if the thread was suspended by OS sleep/hibernation.
        if now.saturating_duration_since(next_emit) > Duration::from_millis(60) {
            next_emit = now + frame_step;
        }
    }
}

fn accumulate_frame(dst: &mut [f32], src: &[f32], gain: f32, mono_sum: bool) {
    if mono_sum {
        for (d, s) in dst.chunks_exact_mut(2).zip(src.chunks_exact(2)) {
            let mono = (s[0] + s[1]) * 0.5 * gain;
            d[0] += mono;
            d[1] += mono;
        }
    } else {
        for (d, &s) in dst.iter_mut().zip(src.iter()) {
            *d += s * gain;
        }
    }
}

