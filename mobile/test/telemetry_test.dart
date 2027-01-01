import 'dart:convert';
import 'package:flutter_test/flutter_test.dart';
import 'package:popcorn_mobile/src/rust/api.dart';
import 'package:popcorn_mobile/bridge/native.dart';

void main() {
  test('Node telemetry maps running status and actual seven-day usage', () {
    final snapshot = MobileSnapshot(
      cacheUsedBytes: 42,
      cacheBudgetBytes: 1 << 24,
      role: 'adminRemoteDelegation',
      nodesJson: jsonEncode([
        {
          'id': 'worker',
          'name': 'Node',
          'online': true,
          'data': {
            'node_alias': 'Studio',
            'targets': [
              {
                'label': 'GPU',
                'id': 'gpu',
                'sharing_profile': 'dedicated',
                'vram_bytes': 24 << 30,
              },
            ],
            'running': {
              'target_id': 'gpu',
              'vram_used_bytes': 4 << 30,
              'collective': 'Lab',
              'model': 'Tiny',
              'binding_id': 'xyz',
            },
            'quiet_hours': {
              'windows': [
                {'start_minute': 1320, 'end_minute': 360},
              ],
            },
            'usage': {
              'days': List.filled(7, [1, 2]),
              'confirmed': [3.4, 6.7],
              'mobile': List.filled(7, List.filled(12, 50)),
            },
          },
        },
      ]),
      pendingJson: '[]',
      collective: 'c',
      members: const ['member'],
      directPeer: false,
    );
    final state = decodeSnapshot(snapshot, 7);
    final node = state.nodes.single;
    expect(node.name, 'Studio');
    expect(node.target.total, 24);
    expect(node.canStop, isTrue);
    expect(node.quiet, '22:00 – 06:00');
    expect(node.profile, 'Dedicated');
    expect(state.usage.contributed, 3.4);
    expect(state.usage.days.last.consumed, 2);
    expect(decodeSnapshot(snapshot, 30).usage.available, isFalse);
  });
}
