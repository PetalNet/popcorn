import Flutter
import UIKit
import Network
import BackgroundTasks
import Security
import LocalAuthentication

private enum KeyError: Error { case unavailable }

// Only the Secure Enclave can unwrap these random secrets. A fresh LAContext
// is used on every root operation and enrollment changes invalidate access.
private func secret(root: Bool, reason: String) throws -> Data {
    let alias = root ? "SecureEnclave/popcorn-root-v1" : "SecureEnclave/popcorn-v1"
    let tag = Data(alias.utf8)
    let context = LAContext()
    context.localizedReason = reason
    context.localizedFallbackTitle = ""
    let query: [CFString: Any] = [
        kSecClass: kSecClassKey, kSecAttrApplicationTag: tag,
        kSecAttrKeyType: kSecAttrKeyTypeECSECPrimeRandom, kSecReturnRef: true,
        kSecAttrTokenID: kSecAttrTokenIDSecureEnclave, kSecUseAuthenticationContext: context
    ]
    var item: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &item)
    let key: SecKey
    let defaults = UserDefaults.standard
    if status == errSecItemNotFound && defaults.data(forKey: alias) == nil {
        let flags: SecAccessControlCreateFlags = root ? [.privateKeyUsage, .biometryCurrentSet] : [.privateKeyUsage]
        guard let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, flags, nil)
        else { throw KeyError.unavailable }
        let attributes: [CFString: Any] = [
            kSecAttrKeyType: kSecAttrKeyTypeECSECPrimeRandom, kSecAttrKeySizeInBits: 256,
            kSecAttrTokenID: kSecAttrTokenIDSecureEnclave,
            kSecPrivateKeyAttrs: [kSecAttrIsPermanent: true, kSecAttrApplicationTag: tag,
                                  kSecAttrAccessControl: access] as [CFString: Any]
        ]
        guard let created = SecKeyCreateRandomKey(attributes as CFDictionary, nil)
        else { throw KeyError.unavailable }
        key = created
    } else {
        guard status == errSecSuccess, let found = item else { throw KeyError.unavailable }
        key = found as! SecKey
    }
    let algorithm = SecKeyAlgorithm.eciesEncryptionCofactorX963SHA256AESGCM
    if defaults.data(forKey: alias) == nil {
        var bytes = [UInt8](repeating: 0, count: 32)
        guard SecRandomCopyBytes(kSecRandomDefault, 32, &bytes) == errSecSuccess,
              let pub = SecKeyCopyPublicKey(key),
              let wrapped = SecKeyCreateEncryptedData(pub, algorithm, Data(bytes) as CFData, nil)
        else { throw KeyError.unavailable }
        defaults.set(wrapped as Data, forKey: alias)
    }
    guard let wrapped = defaults.data(forKey: alias),
          let value = SecKeyCreateDecryptedData(key, algorithm, wrapped as CFData, nil)
    else { throw KeyError.unavailable }
    return value as Data
}

@main
@objc class AppDelegate: FlutterAppDelegate {
    private let monitor = NWPathMonitor()
    private let work = DispatchQueue(label: "ai.popcorn.keys")
    private var channel: FlutterMethodChannel?
    override func application(_ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        GeneratedPluginRegistrant.register(with: self)
        let messenger = registrar(forPlugin: "PopcornHardware")!.messenger()
        let bridge = FlutterMethodChannel(name: "ai.popcorn/mobile", binaryMessenger: messenger)
        channel = bridge
        bridge.setMethodCallHandler { [weak self] call, result in
            if call.method == "directory" {
                result(FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("Popcorn").path)
                return
            }
            guard ["delegation", "unlock"].contains(call.method) else { result(FlutterMethodNotImplemented); return }
            self?.work.async {
                do {
                    let data = try secret(root: call.method == "unlock", reason: "Confirm " + (call.arguments as? String ?? "Popcorn access"))
                    DispatchQueue.main.async { result(FlutterStandardTypedData(bytes: data)) }
                } catch {
                    DispatchQueue.main.async { result(FlutterError(code: "KEYSTORE", message: "Secure Enclave access denied", details: nil)) }
                }
            }
        }
        monitor.pathUpdateHandler = { _ in
            DispatchQueue.main.async { bridge.invokeMethod("networkChange", arguments: nil) }
        }
        monitor.start(queue: work)
        BGTaskScheduler.shared.register(forTaskWithIdentifier: refreshID, using: .main) { [weak self] task in
            guard let self = self else { task.setTaskCompleted(success: false); return }
            self.schedule()
            guard application.isProtectedDataAvailable, !self.monitor.currentPath.isExpensive else {
                task.setTaskCompleted(success: false)
                return
            }
            var pending: BGTask? = task
            let finish: (Bool) -> Void = { ok in
                pending?.setTaskCompleted(success: ok)
                pending = nil
            }
            task.expirationHandler = { DispatchQueue.main.async { finish(false) } }
            bridge.invokeMethod("backgroundRefresh", arguments: nil) { result in
                finish(result as? Bool == true)
            }
        }
        schedule()
        return super.application(application, didFinishLaunchingWithOptions: options)
    }

    private let refreshID = "ai.popcorn.mobile.refresh"
    private func schedule() {
        let request = BGAppRefreshTaskRequest(identifier: refreshID)
        request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
        try? BGTaskScheduler.shared.submit(request)
    }
}
