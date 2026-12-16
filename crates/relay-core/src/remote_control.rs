//! Shared edge-triggered arbiter for bidirectional remote audio direction control.
//!
//! Both desktop (`AudioBridge`) and mobile (`IosAudioEngine`) receive `ApplyRole` packets
//! carrying independent `want_peer_send` (microphone/capture) and `want_peer_play`
//! (speaker/playback) flags. Without per-direction edge triggering, toggling only playback
//! would re-assert `want_peer_send` and re-open a locally closed microphone (or override a
//! local Master Remote switch in bidirectional PC↔PC routing).

use std::collections::HashMap;

/// Concrete per-direction actions produced when an inbound `ApplyRole` is evaluated.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RemoteDirectionActions {
    /// `Some(true)` to start sending audio to the requester, `Some(false)` to stop,
    /// or `None` when the remote's requested send state did not transition.
    pub change_send: Option<bool>,
    /// `Some(true)` to enable playback of the requester's audio, `Some(false)` to pause/mute,
    /// or `None` when the remote's requested playback state did not transition and matches
    /// current local playback state.
    pub change_play: Option<bool>,
}

/// Pure, platform-neutral state machine that edge-triggers inbound remote audio direction
/// commands per paired peer.
#[derive(Clone, Debug, Default)]
pub struct RemoteDirectionArbiter {
    last_requested_send: HashMap<String, bool>,
    last_requested_play: HashMap<String, bool>,
}

impl RemoteDirectionArbiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates an inbound `ApplyRole` from `peer_id`.
    ///
    /// - `current_play_enabled`: optional current local playback state; when `Some(cur)` and
    ///   `want_peer_play != cur`, `change_play` is emitted even if `last_requested_play` had
    ///   the same value earlier (e.g., local user paused playback and remote explicitly starts
    ///   streaming again). Pass `None` if playback is always applied unconditionally by caller.
    /// - `ignore_initial_false_send`: when `true`, the very first `ApplyRole` from a peer with
    ///   `want_peer_send == false` produces `change_send: None` (avoids spurious mic-stop
    ///   notifications on pure playback-only sessions).
    pub fn on_apply_role(
        &mut self,
        peer_id: &str,
        want_peer_send: bool,
        want_peer_play: bool,
        current_play_enabled: Option<bool>,
        ignore_initial_false_send: bool,
    ) -> RemoteDirectionActions {
        let prev_send = self
            .last_requested_send
            .insert(peer_id.to_string(), want_peer_send);
        let change_send = match prev_send {
            Some(prev) if prev != want_peer_send => Some(want_peer_send),
            Some(_) => None,
            None => {
                if ignore_initial_false_send && !want_peer_send {
                    None
                } else {
                    Some(want_peer_send)
                }
            }
        };

        let prev_play = self
            .last_requested_play
            .insert(peer_id.to_string(), want_peer_play);
        let play_differs_from_local =
            current_play_enabled.is_some_and(|enabled| enabled != want_peer_play);
        let change_play = if prev_play != Some(want_peer_play) || play_differs_from_local {
            Some(want_peer_play)
        } else {
            None
        };

        RemoteDirectionActions {
            change_send,
            change_play,
        }
    }

    /// Synchronizes the tracked send state when an explicit single-direction command
    /// (such as `SetMicEnabled`) arrives from `peer_id`.
    pub fn record_explicit_send(&mut self, peer_id: &str, enabled: bool) {
        self.last_requested_send
            .insert(peer_id.to_string(), enabled);
    }

    /// Synchronizes the tracked playback state when an explicit single-direction command
    /// (such as `SetOutputDevice`) arrives from `peer_id`.
    pub fn record_explicit_play(&mut self, peer_id: &str, enabled: bool) {
        self.last_requested_play
            .insert(peer_id.to_string(), enabled);
    }

    /// Clears tracked direction state for a peer (e.g., when unpaired or removed).
    pub fn forget_peer(&mut self, peer_id: &str) {
        self.last_requested_send.remove(peer_id);
        self.last_requested_play.remove(peer_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_only_apply_role_does_not_trigger_mic_on_mobile() {
        let mut arbiter = RemoteDirectionArbiter::new();

        // First ApplyRole enables playback only (want_peer_send = false, want_peer_play = true).
        let actions = arbiter.on_apply_role("pc-1", false, true, Some(false), true);
        assert_eq!(actions.change_send, None);
        assert_eq!(actions.change_play, Some(true));

        // Pausing playback later still does not touch mic.
        let actions = arbiter.on_apply_role("pc-1", false, false, Some(true), true);
        assert_eq!(actions.change_send, None);
        assert_eq!(actions.change_play, Some(false));
    }

    #[test]
    fn unchanged_want_peer_send_never_retriggers_when_only_playback_toggles() {
        let mut arbiter = RemoteDirectionArbiter::new();

        // Peer requests both send and play.
        let first = arbiter.on_apply_role("pc-1", true, true, Some(false), true);
        assert_eq!(first.change_send, Some(true));
        assert_eq!(first.change_play, Some(true));

        // Local user turns off mic manually; remote later pauses playback while still carrying
        // want_peer_send = true -> must NOT re-trigger mic!
        let second = arbiter.on_apply_role("pc-1", true, false, Some(true), true);
        assert_eq!(second.change_send, None);
        assert_eq!(second.change_play, Some(false));
    }

    #[test]
    fn explicit_mic_command_syncs_edge_trigger_baseline() {
        let mut arbiter = RemoteDirectionArbiter::new();
        arbiter.on_apply_role("pc-1", true, true, Some(false), true);

        // Remote explicitly disables mic via SetMicEnabled(false).
        arbiter.record_explicit_send("pc-1", false);

        // Subsequent ApplyRole with want_peer_send = false does not redundantly fire change_send.
        let idle = arbiter.on_apply_role("pc-1", false, false, Some(true), true);
        assert_eq!(idle.change_send, None);
        assert_eq!(idle.change_play, Some(false));

        // Re-enabling send later DOES fire change_send = Some(true).
        let resume = arbiter.on_apply_role("pc-1", true, false, Some(false), true);
        assert_eq!(resume.change_send, Some(true));
        assert_eq!(resume.change_play, None);
    }
}
