//! Application-neutral session state and ports.

pub mod audio;
pub mod denoise;
pub mod discovery;
pub mod pairing;
pub mod remote_control;
pub mod video;
pub mod virtual_cam;
pub mod virtual_mic;

use relay_protocol::{ProtocolVersion, StreamKind};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConnectionState {
    Disconnected,
    Connecting,
    Connected { peer_name: String },
    Reconnecting,
    Failed { reason: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamState {
    Stopped,
    Starting,
    Running,
    Stopping,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionSnapshot {
    pub connection: ConnectionState,
    pub desktop_audio: StreamState,
    pub peer_version: Option<ProtocolVersion>,
}

impl Default for SessionSnapshot {
    fn default() -> Self {
        Self {
            connection: ConnectionState::Disconnected,
            desktop_audio: StreamState::Stopped,
            peer_version: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SessionEvent {
    Connecting,
    Connected {
        peer_name: String,
        version: ProtocolVersion,
    },
    ConnectionLost,
    Failed(String),
    Disconnected,
    StreamStarting(StreamKind),
    StreamStarted(StreamKind),
    StreamStopped(StreamKind),
}

impl SessionSnapshot {
    /// Applies facts reported by platform adapters. UI code never invents these events.
    pub fn apply(&mut self, event: SessionEvent) {
        match event {
            SessionEvent::Connecting => {
                self.connection = ConnectionState::Connecting;
                self.desktop_audio = StreamState::Stopped;
                self.peer_version = None;
            }
            SessionEvent::Connected { peer_name, version } => {
                if ProtocolVersion::CURRENT.is_compatible_with(version) {
                    self.connection = ConnectionState::Connected { peer_name };
                    self.peer_version = Some(version);
                } else {
                    self.connection = ConnectionState::Failed {
                        reason: "协议主版本不兼容".into(),
                    };
                    self.desktop_audio = StreamState::Stopped;
                    self.peer_version = None;
                }
            }
            SessionEvent::ConnectionLost => {
                self.connection = ConnectionState::Reconnecting;
                self.desktop_audio = StreamState::Stopped;
            }
            SessionEvent::Failed(reason) => {
                self.connection = ConnectionState::Failed { reason };
                self.desktop_audio = StreamState::Stopped;
            }
            SessionEvent::Disconnected => *self = Self::default(),
            SessionEvent::StreamStarting(StreamKind::DesktopAudio) => {
                if matches!(self.connection, ConnectionState::Connected { .. }) {
                    self.desktop_audio = StreamState::Starting;
                }
            }
            SessionEvent::StreamStarted(StreamKind::DesktopAudio) => {
                if matches!(self.connection, ConnectionState::Connected { .. }) {
                    self.desktop_audio = StreamState::Running;
                }
            }
            SessionEvent::StreamStopped(StreamKind::DesktopAudio) => {
                self.desktop_audio = StreamState::Stopped;
            }
            SessionEvent::StreamStarting(_)
            | SessionEvent::StreamStarted(_)
            | SessionEvent::StreamStopped(_) => {}
        }
    }
}

/// Capture is a platform boundary. The Windows adapter will implement this in M0.
pub trait AudioCapture: Send {
    type Error: std::error::Error + Send + Sync + 'static;

    fn start(&mut self) -> Result<(), Self::Error>;
    fn stop(&mut self) -> Result<(), Self::Error>;
}

#[cfg(test)]
mod tests {
    use super::{ConnectionState, SessionEvent, SessionSnapshot, StreamState};
    use relay_protocol::{ProtocolVersion, StreamKind};

    #[test]
    fn connection_loss_stops_stale_audio() {
        let mut session = SessionSnapshot::default();
        session.apply(SessionEvent::Connected {
            peer_name: "Phone".into(),
            version: ProtocolVersion::CURRENT,
        });
        session.apply(SessionEvent::StreamStarted(StreamKind::DesktopAudio));
        session.apply(SessionEvent::ConnectionLost);

        assert_eq!(session.connection, ConnectionState::Reconnecting);
        assert_eq!(session.desktop_audio, StreamState::Stopped);
    }

    #[test]
    fn disconnected_session_ignores_stale_stream_events() {
        let mut session = SessionSnapshot::default();
        session.apply(SessionEvent::StreamStarted(StreamKind::DesktopAudio));
        assert_eq!(session.desktop_audio, StreamState::Stopped);
    }

    #[test]
    fn incompatible_peer_cannot_keep_a_stream_running() {
        let mut session = SessionSnapshot::default();
        session.apply(SessionEvent::Connected {
            peer_name: "Phone".into(),
            version: ProtocolVersion::CURRENT,
        });
        session.apply(SessionEvent::StreamStarted(StreamKind::DesktopAudio));
        session.apply(SessionEvent::Connected {
            peer_name: "Other phone".into(),
            version: ProtocolVersion {
                major: ProtocolVersion::CURRENT.major + 1,
                minor: 0,
            },
        });

        assert!(matches!(session.connection, ConnectionState::Failed { .. }));
        assert_eq!(session.desktop_audio, StreamState::Stopped);
        assert_eq!(session.peer_version, None);
    }
}
