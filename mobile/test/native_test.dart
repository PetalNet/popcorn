import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show ExternalLibrary;
import 'package:flutter_test/flutter_test.dart';
import 'package:popcorn_mobile/src/rust/api.dart';
import 'package:popcorn_mobile/src/rust/frb_generated.dart';
import 'package:popcorn_mobile/bridge/native.dart';

void main() {
  final name = 'libpopcorn_mobile_ffi.${Platform.isMacOS ? "dylib" : "so"}';
  final built = File('../target/debug/$name');
  final tested = File('../target/debug/deps/$name');
  final lib =
      tested.existsSync() &&
          (!built.existsSync() ||
              tested.lastModifiedSync().isAfter(built.lastModifiedSync()))
      ? tested
      : built;
  test(
    'Generated bindings classify real QR wire bytes and reject offline Stop Now',
    () async {
      await RustLib.init(
        externalLibrary: ExternalLibrary.open(lib.absolute.path),
      );
      final dir = await Directory.systemTemp.createTemp('mobile-test');
      try {
        await initializeSession(
          keystoreAlias: 'StrongBox/popcorn-v1',
          storageDir: dir.path,
          hardwareSecret: Uint8List(32)..fillRange(0, 32, 7),
        );
        for (final kind in QrClassification.values) {
          final qr = Uint8List(146)
            ..setAll(0, [80, 67, 1, (kind.index + 1) << 4]);
          expect(
            await decodeAndClassifyQr(qrBytesOrB64: base64Encode(qr)),
            kind,
          );
        }
        final state = await snapshot(days: 7);
        expect(state.cacheBudgetBytes, 16 * 1024 * 1024);
        expect(state.cacheUsedBytes, 0);
        expect(decodeSnapshot(state, 7).role, isNull);
        await expectLater(
          executeRemoteCommand(
            nodeId: 'node',
            command: Command(
              action: Action.stopNow,
              value: '',
              collective: '',
              sha256: '',
              count: 1,
              overrideClaim: false,
              biometricProofToken: Uint8List(0),
            ),
            nodeOnline: false,
            nowUnix: 0,
          ),
          throwsA(
            predicate(
              (Object e) => e.toString().contains(
                'cannot queue Stop Now for offline Node',
              ),
            ),
          ),
        );
        expect((await snapshot(days: 7)).pendingJson, '[]');
      } finally {
        await dir.delete(recursive: true);
      }
    },
    skip: lib.existsSync()
        ? false
        : 'Run cargo build -p popcorn-mobile-ffi first',
  );
}
