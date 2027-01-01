import 'dart:typed_data';
import 'package:flutter_test/flutter_test.dart';
import 'package:popcorn_mobile/bridge/popcorn_bridge.dart';
import 'package:popcorn_mobile/models/popcorn_models.dart';

class Gate implements BiometricGate {
  bool allow = false;
  final calls = <BiometricAction>[];
  @override
  Future<bool> confirm(BiometricAction action) async {
    calls.add(action);
    return allow;
  }
}

void main() {
  late InMemoryPopcornBridge b;
  late Gate gate;
  late DateTime now;
  setUp(() {
    now = DateTime.utc(2026);
    gate = Gate();
    b = InMemoryPopcornBridge(gate: gate, clock: () => now);
  });
  const quiet = Command(
    'mini',
    BiometricAction.updateQuietHours,
    value: '20:00 – 08:00',
  );
  const accept = Command(
    'mini',
    BiometricAction.acceptModelRequest,
    value: 'r1',
  );
  test('Stop Now cannot enter the queue by either path', () async {
    const stop = Command('mini', BiometricAction.stopNow);
    expect(() => PendingIntent(stop, now), throwsStateError);
    await expectLater(b.send(stop), throwsStateError);
    expect(b.state.pending, isEmpty);
  });
  test('both offline actions expire exactly at 15 minutes', () async {
    for (final command in [quiet, accept]) {
      expect((await b.send(command)).delivery, Delivery.pending);
    }
    now = now.add(const Duration(minutes: 14, seconds: 59));
    await b.refresh();
    expect(b.state.pending, hasLength(2));
    now = now.add(const Duration(seconds: 1));
    await b.setOnline('mini', true);
    expect(b.state.pending, isEmpty);
    expect(b.state.node('mini').quiet, isNot(quiet.value));
    expect(b.state.requests.first.claims, 0);
  });
  test('pending commands apply once on reconnect', () async {
    await b.send(quiet);
    await b.send(accept);
    await b.setOnline('mini', true);
    await b.refresh();
    expect(b.state.node('mini').quiet, quiet.value);
    expect(b.state.requests.first.claims, 1);
    expect(b.state.pending, isEmpty);
  });
  test('one-tap actions never prompt, pause ends after 2 hours', () async {
    await b.send(const Command('studio', BiometricAction.pause2h));
    expect(b.state.nodes.first.pausedUntil, now.add(const Duration(hours: 2)));
    now = now.add(const Duration(hours: 2));
    await b.refresh();
    expect(b.state.nodes.first.pausedUntil, isNull);
    b = InMemoryPopcornBridge(gate: gate);
    await b.send(const Command('studio', BiometricAction.stopNow));
    await b.send(
      const Command('studio', BiometricAction.acceptModelRequest, value: 'r1'),
    );
    await b.send(quiet);
    expect(gate.calls, isEmpty);
  });
  test(
    'sensitive operations fail closed, including votes and issuance',
    () async {
      for (final action in [
        BiometricAction.promoteToAdminDevice,
        BiometricAction.issueInviteTicket,
        BiometricAction.voteRosterRemoval,
        BiometricAction.revokeNodeDelegation,
      ]) {
        final cmd = Command(
          'studio',
          action,
          collective: 'Family',
          value: 'Sarah',
        );
        final role = b.state.role;
        gate.allow = false;
        await expectLater(b.send(cmd), throwsStateError);
        expect(gate.calls.last, action);
        expect(b.state.role, role);
        gate.allow = true;
        final result = await b.send(cmd);
        if (action == BiometricAction.issueInviteTicket) {
          expect(result.ticket, hasLength(146));
        }
        expect(gate.calls.where((a) => a == action), hasLength(2));
      }
      expect(b.state.role, isNull);
    },
  );
  test('admin-remote cannot issue even with a permissive gate', () async {
    gate.allow = true;
    await expectLater(
      b.send(
        const Command(
          'studio',
          BiometricAction.issueInviteTicket,
          collective: 'Family',
        ),
      ),
      throwsA(
        isA<StateError>().having(
          (e) => e.message,
          'role',
          'Promote to Admin Device first.',
        ),
      ),
    );
    expect(
      MobileAuthRole.adminRemoteDelegation.renewal,
      const Duration(days: 90),
    );
  });
  test('cache stores at most 16 MiB and promotes reads', () {
    final c = ThinCache();
    const max = 16 * 1024 * 1024;
    c.put('a', Uint8List(4));
    c.put('b', Uint8List(4));
    c.read('a');
    c.put('c', Uint8List(max - 4));
    expect(c.bytes, max);
    expect(c.read('b'), isNull);
    expect(c.read('a'), isNotNull);
    c.put('c', Uint8List(1));
    expect(c.bytes, 5);
    expect(() => c.put('d', Uint8List(max + 1)), throwsArgumentError);
    expect(c.bytes, 5);
  });
  test('quota and existing claims prevent unintended downloads', () async {
    await expectLater(
      b.send(
        const Command(
          'studio',
          BiometricAction.acceptModelRequest,
          value: 'r2',
        ),
      ),
      throwsStateError,
    );
    await b.send(
      const Command('studio', BiometricAction.updateQuota, value: '39'),
    );
    await expectLater(
      b.send(
        const Command(
          'studio',
          BiometricAction.acceptModelRequest,
          value: 'r1',
        ),
      ),
      throwsStateError,
    );
    expect(b.state.node('studio').used, 38);
  });

  test('idle Nodes pause and pending minutes count down', () async {
    await b.send(const Command('air', BiometricAction.pause2h));
    expect(b.state.node('air').pausedUntil, now.add(const Duration(hours: 2)));
    await b.send(quiet);
    expect(
      b.state.pending.single.remaining(
        now.add(const Duration(minutes: 14, seconds: 59)),
      ),
      contains('1 min left'),
    );
  });
  test('preview tickets cannot pair, grant privileges or replay', () async {
    gate.allow = true;
    await b.send(const Command('studio', BiometricAction.promoteToAdminDevice));
    final bytes = (await b.send(
      const Command(
        'studio',
        BiometricAction.issueInviteTicket,
        collective: 'Family',
      ),
    )).ticket!;
    b.state.role = null;
    await expectLater(b.pair(bytes), throwsFormatException);
    await b.redeem(bytes);
    expect(b.state.role, isNull);
    await expectLater(b.redeem(bytes), throwsFormatException);
  });
  test(
    'roster vote rejects target from another Collective before biometrics',
    () async {
      b.state.role = MobileAuthRole.promotedAdminDevice;
      await expectLater(
        b.send(
          const Command(
            'studio',
            BiometricAction.voteRosterRemoval,
            collective: 'Workshop',
            value: 'Sarah',
          ),
        ),
        throwsStateError,
      );
      expect(gate.calls, isEmpty);
    },
  );
}
