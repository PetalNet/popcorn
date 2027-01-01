import 'dart:typed_data';
import 'package:flutter_test/flutter_test.dart';
import 'package:popcorn_mobile/bridge/popcorn_bridge.dart';
import 'package:popcorn_mobile/bridge/sample.dart';
import 'package:popcorn_mobile/models/popcorn_models.dart';

class TestKeys implements HardwareKeystore {
  @override
  Future<DelegationHandle> delegationHandle() async =>
      (hardware: KeyHardware.strongBox, alias: 'test');
}

class TestApi implements MobileFfiApi {
  bool failRefresh = false;
  final calls = <Duration?>[];
  @override
  Future<CompanionState> snapshot(
    DelegationHandle handle, {
    required bool preferWifi,
    required int cacheBudget,
  }) async {
    expect(handle.alias, 'test');
    expect(preferWifi, isTrue);
    expect(cacheBudget, 16 * 1024 * 1024);
    if (failRefresh) throw StateError('offline');
    return sampleState();
  }

  @override
  Future<Reply> execute(
    DelegationHandle handle,
    Command command, {
    required Duration? offlineTtl,
  }) async {
    calls.add(offlineTtl);
    return applied;
  }

  @override
  Future<void> pair(DelegationHandle handle, Uint8List qr) async {
    expect(qr.length, 146);
  }
}

void main() {
  test(
    'FFI initializes once, checks QR length and passes TTL only for deferrable commands',
    () async {
      final api = TestApi();
      var initialized = false;
      final bridge = await LiveFfiPopcornBridge.connect(
        initialize: () async {
          initialized = true;
        },
        bindings: () {
          expect(initialized, isTrue);
          return api;
        },
        keys: TestKeys(),
      );
      await expectLater(bridge.pair(Uint8List(145)), throwsFormatException);
      await bridge.pair(Uint8List(146));
      await expectLater(
        bridge.send(const Command('mini', BiometricAction.stopNow)),
        throwsStateError,
      );
      await bridge.send(const Command('studio', BiometricAction.stopNow));
      await bridge.send(
        const Command(
          'mini',
          BiometricAction.updateQuietHours,
          value: '20:00 – 06:00',
        ),
      );
      await bridge.send(
        const Command('mini', BiometricAction.acceptModelRequest, value: 'r1'),
      );
      expect(api.calls, [
        null,
        const Duration(minutes: 15),
        const Duration(minutes: 15),
      ]);
    },
  );

  test('a failed follow-up refresh cannot discard success', () async {
    final api = TestApi()..failRefresh = true;
    final b = LiveFfiPopcornBridge(api, TestKeys(), sampleState());
    expect(
      await b.send(const Command('air', BiometricAction.pause2h)),
      applied,
    );
    await Future<void>.delayed(Duration.zero);
    expect(api.calls, hasLength(1));
  });
}
