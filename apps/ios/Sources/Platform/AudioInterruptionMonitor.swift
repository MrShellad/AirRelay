import AVFoundation
import CallKit
import Foundation

/// Platform-layer observer that detects cellular/VoIP calls (`CallKit.CXCallObserver`),
/// `AVAudioSession` interruptions (phone, FaceTime, WeChat/QQ voice, Siri, alarms),
/// secondary audio silence hints, and media-service resets.
///
/// Decoupling rule:
/// - Lives strictly in `Platform` and owns no streaming state or UI logic.
/// - Emits deduplicated `onYieldBegan` / `onYieldEnded` / `onMediaServicesReset` signals
///   on the main queue so `AirRelayCoordinator` can pause and auto-resume cleanly.
final class AudioInterruptionMonitor: NSObject, CXCallObserverDelegate {
    private let callObserver = CXCallObserver()
    private var interruptionObserver: NSObjectProtocol?
    private var secondarySilenceObserver: NSObjectProtocol?
    private var mediaResetObserver: NSObjectProtocol?

    private var isAudioSessionInterrupted = false
    private var hasActiveCall = false
    private var isSecondaryAudioSilenced = false
    private var wasYielding = false
    private var isStarted = false

    var isYielding: Bool {
        isAudioSessionInterrupted || hasActiveCall || isSecondaryAudioSilenced
    }

    var onYieldBegan: ((String) -> Void)?
    var onYieldEnded: (() -> Void)?
    var onMediaServicesReset: (() -> Void)?

    deinit {
        stop()
    }

    func start() {
        guard !isStarted else { return }
        isStarted = true

        callObserver.setDelegate(self, queue: .main)
        hasActiveCall = callObserver.calls.contains(where: { !$0.hasEnded })
        wasYielding = isYielding

        let center = NotificationCenter.default
        let session = AVAudioSession.sharedInstance()

        interruptionObserver = center.addObserver(
            forName: AVAudioSession.interruptionNotification,
            object: session,
            queue: .main
        ) { [weak self] notification in
            self?.handleAudioInterruption(notification)
        }

        secondarySilenceObserver = center.addObserver(
            forName: AVAudioSession.silenceSecondaryAudioHintNotification,
            object: session,
            queue: .main
        ) { [weak self] notification in
            self?.handleSecondaryAudioSilence(notification)
        }

        mediaResetObserver = center.addObserver(
            forName: AVAudioSession.mediaServicesWereResetNotification,
            object: session,
            queue: .main
        ) { [weak self] _ in
            guard let self else { return }
            self.isAudioSessionInterrupted = false
            self.isSecondaryAudioSilenced = false
            self.wasYielding = self.isYielding
            self.onMediaServicesReset?()
        }
    }

    func stop() {
        guard isStarted else { return }
        isStarted = false

        let center = NotificationCenter.default
        if let interruptionObserver {
            center.removeObserver(interruptionObserver)
            self.interruptionObserver = nil
        }
        if let secondarySilenceObserver {
            center.removeObserver(secondarySilenceObserver)
            self.secondarySilenceObserver = nil
        }
        if let mediaResetObserver {
            center.removeObserver(mediaResetObserver)
            self.mediaResetObserver = nil
        }
        callObserver.setDelegate(nil, queue: nil)
        isAudioSessionInterrupted = false
        hasActiveCall = false
        isSecondaryAudioSilenced = false
        wasYielding = false
    }

    // MARK: - CXCallObserverDelegate

    func callObserver(_ callObserver: CXCallObserver, callChanged call: CXCall) {
        let activeNow = callObserver.calls.contains(where: { !$0.hasEnded })
        guard activeNow != hasActiveCall else { return }
        hasActiveCall = activeNow
        evaluateYieldTransition(reason: "检测到系统来电或语音通话，已自动避让暂停")
    }

    // MARK: - AVAudioSession Notifications

    private func handleAudioInterruption(_ notification: Notification) {
        guard let userInfo = notification.userInfo,
              let rawType = userInfo[AVAudioSessionInterruptionTypeKey] as? UInt,
              let type = AVAudioSession.InterruptionType(rawValue: rawType) else {
            return
        }

        switch type {
        case .began:
            isAudioSessionInterrupted = true
            evaluateYieldTransition(reason: "电话、Siri 或其他语音服务正在使用音频，已自动避让暂停")
        case .ended:
            isAudioSessionInterrupted = false
            // Refresh CallKit state in case a call ended simultaneously with interruption end.
            hasActiveCall = callObserver.calls.contains(where: { !$0.hasEnded })
            evaluateYieldTransition(reason: "")
        @unknown default:
            break
        }
    }

    private func handleSecondaryAudioSilence(_ notification: Notification) {
        guard let userInfo = notification.userInfo,
              let rawType = userInfo[AVAudioSessionSilenceSecondaryAudioHintTypeKey] as? UInt,
              let hint = AVAudioSession.SilenceSecondaryAudioHintType(rawValue: rawType) else {
            return
        }

        switch hint {
        case .begin:
            isSecondaryAudioSilenced = true
            evaluateYieldTransition(reason: "其他应用正在独占语音或播报，已自动避让暂停")
        case .end:
            isSecondaryAudioSilenced = false
            evaluateYieldTransition(reason: "")
        @unknown default:
            break
        }
    }

    private func evaluateYieldTransition(reason: String) {
        let nowYielding = isYielding
        if nowYielding && !wasYielding {
            wasYielding = true
            onYieldBegan?(reason)
        } else if !nowYielding && wasYielding {
            wasYielding = false
            onYieldEnded?()
        }
    }
}
