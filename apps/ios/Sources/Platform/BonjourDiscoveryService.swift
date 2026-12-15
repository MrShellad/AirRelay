import Darwin
import Foundation

/// Native Apple Bonjour LAN discovery and advertisement adapter (`_airrelay._udp`).
///
/// Uses `NetService` / `NetServiceBrowser` so AirRelay can:
/// 1. Advertise the UDP/TCP port already bound by Rust without socket port conflicts.
/// 2. Resolve peer IPv4 addresses, ports, and TXT records passively through `mDNSResponder`
///    without requiring the restricted Apple Multicast Networking entitlement.
final class BonjourDiscoveryService: NSObject {
    private struct PublishConfig {
        let serviceType: String
        let serviceName: String
        let port: UInt16
        let txtRecords: [String: String]
    }

    var onPeerResolved: ((String, UInt16, [String: String]) -> Void)?
    var onPeerRemoved: ((String) -> Void)?
    var onPublishStateChanged: ((Bool, String?) -> Void)?
    var onBrowseError: ((Int, String) -> Void)?

    private var advertiser: NetService?
    private var browser: NetServiceBrowser?
    private var resolvingServices: [NetService] = []
    private var serviceNameToDeviceId: [String: String] = [:]
    private var activeServiceType: String?
    private var activePublishConfig: PublishConfig?
    private var isBrowsingPaused = false
    private var needsRepublishOnResume = false
    private var pendingResumeWorkItem: DispatchWorkItem?

    func start(
        serviceType: String,
        serviceName: String,
        port: UInt16,
        txtRecords: [String: String]
    ) {
        stop()

        let normalizedType = serviceType.hasSuffix(".") ? serviceType : "\(serviceType)."
        let config = PublishConfig(
            serviceType: normalizedType,
            serviceName: serviceName,
            port: port,
            txtRecords: txtRecords
        )
        activeServiceType = normalizedType
        activePublishConfig = config
        isBrowsingPaused = false
        needsRepublishOnResume = false

        startPublisher(with: config)
        startBrowser(serviceType: normalizedType)
    }

    func refreshBrowse(serviceType: String) {
        let normalizedType = serviceType.hasSuffix(".") ? serviceType : "\(serviceType)."
        activeServiceType = normalizedType
        guard !isBrowsingPaused else { return }

        pendingResumeWorkItem?.cancel()
        pendingResumeWorkItem = nil
        startBrowser(serviceType: normalizedType)
    }

    /// Pauses active Bonjour scanning when the app moves to background so iOS does not
    /// trigger `-72000` policy-denied errors while backgrounded.
    func pauseBrowsing(markRepublishNeeded: Bool = false) {
        if markRepublishNeeded {
            needsRepublishOnResume = true
        }
        pendingResumeWorkItem?.cancel()
        pendingResumeWorkItem = nil
        guard !isBrowsingPaused else { return }
        isBrowsingPaused = true

        browser?.stop()
        browser = nil
        resolvingServices.forEach { $0.stop() }
        resolvingServices.removeAll()
    }

    /// Resumes active Bonjour scanning after returning to foreground.
    func resumeBrowsing() {
        guard isBrowsingPaused else { return }
        isBrowsingPaused = false
        pendingResumeWorkItem?.cancel()

        // Slight delay lets iOS lift background local-network suspension before browsing restarts.
        let workItem = DispatchWorkItem { [weak self] in
            guard let self, !self.isBrowsingPaused else { return }
            self.pendingResumeWorkItem = nil
            if self.needsRepublishOnResume, let config = self.activePublishConfig {
                self.needsRepublishOnResume = false
                self.startPublisher(with: config)
            }
            if let serviceType = self.activeServiceType {
                self.startBrowser(serviceType: serviceType)
            }
        }
        pendingResumeWorkItem = workItem
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25, execute: workItem)
    }

    func stop() {
        pendingResumeWorkItem?.cancel()
        pendingResumeWorkItem = nil
        isBrowsingPaused = false
        needsRepublishOnResume = false
        activeServiceType = nil
        activePublishConfig = nil

        browser?.stop()
        browser = nil

        advertiser?.stop()
        advertiser = nil

        resolvingServices.forEach { $0.stop() }
        resolvingServices.removeAll()
        serviceNameToDeviceId.removeAll()
        onPublishStateChanged?(false, nil)
    }

    private func startPublisher(with config: PublishConfig) {
        advertiser?.stop()
        let publisher = NetService(
            domain: "local.",
            type: config.serviceType,
            name: config.serviceName,
            port: Int32(config.port)
        )
        publisher.delegate = self
        var txtDataMap: [String: Data] = [:]
        for (key, value) in config.txtRecords {
            txtDataMap[key] = Data(value.utf8)
        }
        publisher.setTXTRecord(NetService.data(fromTXTRecord: txtDataMap))
        publisher.publish()
        self.advertiser = publisher
    }

    private func startBrowser(serviceType: String) {
        browser?.stop()
        resolvingServices.forEach { $0.stop() }
        resolvingServices.removeAll()

        let nextBrowser = NetServiceBrowser()
        nextBrowser.delegate = self
        nextBrowser.searchForServices(ofType: serviceType, inDomain: "local.")
        self.browser = nextBrowser
    }

    private static func decodeTXTRecords(from data: Data?) -> [String: String] {
        guard let data else { return [:] }
        let rawMap = NetService.dictionary(fromTXTRecord: data)
        var result: [String: String] = [:]
        result.reserveCapacity(rawMap.count)
        for (key, valueData) in rawMap {
            if let text = String(data: valueData, encoding: .utf8) {
                result[key] = text
            }
        }
        return result
    }

    private static func extractPreferredIPAddress(from addresses: [Data]?) -> String? {
        guard let addresses else { return nil }
        var fallbackIPv6: String?
        for data in addresses {
            let resolved: (isV4: Bool, ip: String)? = data.withUnsafeBytes { rawBuffer in
                guard let base = rawBuffer.baseAddress,
                      rawBuffer.count >= MemoryLayout<sockaddr>.size else {
                    return nil
                }
                let sa = base.assumingMemoryBound(to: sockaddr.self)
                if sa.pointee.sa_family == sa_family_t(AF_INET),
                   rawBuffer.count >= MemoryLayout<sockaddr_in>.size {
                    var addr = base.assumingMemoryBound(to: sockaddr_in.self).pointee.sin_addr
                    var buffer = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
                    guard inet_ntop(AF_INET, &addr, &buffer, socklen_t(INET_ADDRSTRLEN)) != nil else {
                        return nil
                    }
                    let ip = String(cString: buffer)
                    if !ip.isEmpty && ip != "0.0.0.0" && ip != "127.0.0.1" {
                        return (true, ip)
                    }
                } else if sa.pointee.sa_family == sa_family_t(AF_INET6),
                          rawBuffer.count >= MemoryLayout<sockaddr_in6>.size {
                    var addr6 = base.assumingMemoryBound(to: sockaddr_in6.self).pointee.sin6_addr
                    var buffer = [CChar](repeating: 0, count: Int(INET6_ADDRSTRLEN))
                    guard inet_ntop(AF_INET6, &addr6, &buffer, socklen_t(INET6_ADDRSTRLEN)) != nil else {
                        return nil
                    }
                    let ip = String(cString: buffer)
                    let lower = ip.lowercased()
                    // Skip loopback, unspecified, multicast, and bare fe80:: link-local addresses.
                    if !ip.isEmpty && lower != "::1" && lower != "::"
                        && !lower.hasPrefix("fe8") && !lower.hasPrefix("fe9")
                        && !lower.hasPrefix("fea") && !lower.hasPrefix("feb")
                        && !lower.hasPrefix("ff") {
                        return (false, ip)
                    }
                }
                return nil
            }
            if let resolved {
                if resolved.isV4 {
                    return resolved.ip
                } else if fallbackIPv6 == nil {
                    fallbackIPv6 = resolved.ip
                }
            }
        }
        return fallbackIPv6
    }
}

extension BonjourDiscoveryService: NetServiceBrowserDelegate {
    func netServiceBrowser(
        _ browser: NetServiceBrowser,
        didFind service: NetService,
        moreComing: Bool
    ) {
        service.delegate = self
        resolvingServices.append(service)
        service.resolve(withTimeout: 5.0)
    }

    func netServiceBrowser(
        _ browser: NetServiceBrowser,
        didRemove service: NetService,
        moreComing: Bool
    ) {
        resolvingServices.removeAll { $0 === service }
        if let deviceId = serviceNameToDeviceId.removeValue(forKey: service.name) {
            onPeerRemoved?(deviceId)
        }
    }

    func netServiceBrowser(
        _ browser: NetServiceBrowser,
        didNotSearch errorDict: [String: NSNumber]
    ) {
        guard browser === self.browser, !isBrowsingPaused else { return }
        let code = errorDict[NetService.errorCode]?.intValue ?? -1
        onBrowseError?(code, "局域网扫描受限（错误码 \(code)），请检查本地网络权限")
    }
}

extension BonjourDiscoveryService: NetServiceDelegate {
    func netServiceDidPublish(_ sender: NetService) {
        if sender === advertiser {
            onPublishStateChanged?(true, nil)
        }
    }

    func netService(_ sender: NetService, didNotPublish errorDict: [String: NSNumber]) {
        guard sender === advertiser else { return }
        if isBrowsingPaused {
            needsRepublishOnResume = true
            return
        }
        let code = errorDict[NetService.errorCode]?.intValue ?? -1
        onPublishStateChanged?(false, "局域网广播失败（错误码 \(code)）")
    }

    func netServiceDidResolveAddress(_ sender: NetService) {
        guard sender.port > 0, sender.port <= Int(UInt16.max),
              let ip = Self.extractPreferredIPAddress(from: sender.addresses) else {
            return
        }
        let txt = Self.decodeTXTRecords(from: sender.txtRecordData())
        if let deviceId = txt["id"], !deviceId.isEmpty {
            serviceNameToDeviceId[sender.name] = deviceId
        }
        onPeerResolved?(ip, UInt16(sender.port), txt)
    }

    func netService(_ sender: NetService, didNotResolve errorDict: [String: NSNumber]) {
        resolvingServices.removeAll { $0 === sender }
    }
}
