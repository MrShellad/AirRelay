import Darwin
import Foundation

/// Native Apple Bonjour LAN discovery and advertisement adapter (`_airrelay._udp`).
///
/// Uses `NetService` / `NetServiceBrowser` so AirRelay can:
/// 1. Advertise the UDP/TCP port already bound by Rust without socket port conflicts.
/// 2. Resolve peer IPv4 addresses, ports, and TXT records passively through `mDNSResponder`
///    without requiring the restricted Apple Multicast Networking entitlement.
final class BonjourDiscoveryService: NSObject {
    var onPeerResolved: ((String, UInt16, [String: String]) -> Void)?
    var onPeerRemoved: ((String) -> Void)?
    var onPublishStateChanged: ((Bool, String?) -> Void)?

    private var advertiser: NetService?
    private var browser: NetServiceBrowser?
    private var resolvingServices: [NetService] = []
    private var serviceNameToDeviceId: [String: String] = [:]

    func start(
        serviceType: String,
        serviceName: String,
        port: UInt16,
        txtRecords: [String: String]
    ) {
        stop()

        let normalizedType = serviceType.hasSuffix(".") ? serviceType : "\(serviceType)."

        let publisher = NetService(
            domain: "local.",
            type: normalizedType,
            name: serviceName,
            port: Int32(port)
        )
        publisher.delegate = self
        var txtDataMap: [String: Data] = [:]
        for (key, value) in txtRecords {
            txtDataMap[key] = Data(value.utf8)
        }
        publisher.setTXTRecord(NetService.data(fromTXTRecord: txtDataMap))
        publisher.publish()
        self.advertiser = publisher

        let browser = NetServiceBrowser()
        browser.delegate = self
        browser.searchForServices(ofType: normalizedType, inDomain: "local.")
        self.browser = browser
    }

    func refreshBrowse(serviceType: String) {
        let normalizedType = serviceType.hasSuffix(".") ? serviceType : "\(serviceType)."
        browser?.stop()
        resolvingServices.forEach { $0.stop() }
        resolvingServices.removeAll()

        let nextBrowser = NetServiceBrowser()
        nextBrowser.delegate = self
        nextBrowser.searchForServices(ofType: normalizedType, inDomain: "local.")
        self.browser = nextBrowser
    }

    func stop() {
        browser?.stop()
        browser = nil

        advertiser?.stop()
        advertiser = nil

        resolvingServices.forEach { $0.stop() }
        resolvingServices.removeAll()
        serviceNameToDeviceId.removeAll()
        onPublishStateChanged?(false, nil)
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

    private static func extractIPv4Address(from addresses: [Data]?) -> String? {
        guard let addresses else { return nil }
        for data in addresses {
            let ip: String? = data.withUnsafeBytes { rawBuffer in
                guard let base = rawBuffer.baseAddress,
                      rawBuffer.count >= MemoryLayout<sockaddr_in>.size else {
                    return nil
                }
                let sa = base.assumingMemoryBound(to: sockaddr.self)
                guard sa.pointee.sa_family == sa_family_t(AF_INET) else {
                    return nil
                }
                var addr = base.assumingMemoryBound(to: sockaddr_in.self).pointee.sin_addr
                var buffer = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
                guard inet_ntop(AF_INET, &addr, &buffer, socklen_t(INET_ADDRSTRLEN)) != nil else {
                    return nil
                }
                return String(cString: buffer)
            }
            if let ip, !ip.isEmpty, ip != "0.0.0.0", ip != "127.0.0.1" {
                return ip
            }
        }
        return nil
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
        let code = errorDict[NetService.errorCode]?.intValue ?? -1
        onPublishStateChanged?(false, "局域网扫描受限（错误码 \(code)），请检查本地网络权限")
    }
}

extension BonjourDiscoveryService: NetServiceDelegate {
    func netServiceDidPublish(_ sender: NetService) {
        if sender === advertiser {
            onPublishStateChanged?(true, nil)
        }
    }

    func netService(_ sender: NetService, didNotPublish errorDict: [String: NSNumber]) {
        if sender === advertiser {
            let code = errorDict[NetService.errorCode]?.intValue ?? -1
            onPublishStateChanged?(false, "局域网广播失败（错误码 \(code)）")
        }
    }

    func netServiceDidResolveAddress(_ sender: NetService) {
        guard sender.port > 0, sender.port <= Int(UInt16.max),
              let ip = Self.extractIPv4Address(from: sender.addresses) else {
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
