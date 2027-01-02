import 'dart:convert';
import 'dart:io';
import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show ExternalLibrary;
import '../src/rust/api.dart' as rust;
import '../src/rust/frb_generated.dart';
import '../models/popcorn_models.dart';
import 'popcorn_bridge.dart';

const platform = MethodChannel('ai.popcorn/mobile');

void zeroizeBytes(Uint8List bytes) {
  try {
    bytes.fillRange(0, bytes.length, 0);
  } on UnsupportedError {
    // Platform channel ByteData views are read-only in Flutter.
  }
}

class StartupFailure implements Exception {
  const StartupFailure(this.phase, this.detail);
  final String phase;
  final String detail;

  @override
  String toString() => 'Startup failed during $phase: $detail';
}

String describeStartupError(Object error) {
  String raw;
  if (error is StartupFailure) {
    return error.detail;
  } else if (error is PlatformException) {
    final msg = error.message?.trim();
    raw = msg == null || msg.isEmpty ? error.code : '${error.code}: $msg';
  } else if (error is MissingPluginException) {
    final msg = error.message?.trim();
    raw = msg == null || msg.isEmpty
        ? 'MissingPluginException'
        : 'MissingPluginException: $msg';
  } else {
    final firstLine = error.toString().split('\n').first.trim();
    raw = firstLine.isEmpty ? '${error.runtimeType}' : firstLine;
  }
  final sanitized = raw
      .replaceAll(RegExp(r'/[^\s,;:]+'), '<path>')
      .replaceAll(RegExp(r'[0-9a-fA-F]{32,}'), '<redacted>')
      .replaceAll(RegExp(r'\s+'), ' ')
      .trim();
  return sanitized.length > 180
      ? '${sanitized.substring(0, 180)}...'
      : sanitized;
}

class PlatformKeys implements HardwareKeystore {
  @override
  Future<DelegationHandle> delegationHandle() async => Platform.isIOS
      ? (hardware: KeyHardware.secureEnclave, alias: 'SecureEnclave/popcorn-v1')
      : (hardware: KeyHardware.strongBox, alias: 'StrongBox/popcorn-v1');

  Future<void> initialize() async {
    final handle = await delegationHandle();
    final String? path;
    try {
      path = await platform.invokeMethod<String>('directory');
    } catch (e) {
      throw StartupFailure('storage directory', describeStartupError(e));
    }
    if (path == null || path.isEmpty) {
      throw const StartupFailure(
        'storage directory',
        'App storage directory unavailable',
      );
    }
    final Uint8List? secret;
    try {
      secret = await platform.invokeMethod<Uint8List>('delegation');
    } catch (e) {
      throw StartupFailure('hardware keystore', describeStartupError(e));
    }
    if (secret == null || secret.length != 32) {
      throw const StartupFailure(
        'hardware keystore',
        'Hardware keystore returned invalid secret',
      );
    }
    try {
      await rust.initializeSession(
        keystoreAlias: handle.alias,
        storageDir: path,
        hardwareSecret: secret,
      );
    } catch (e) {
      throw StartupFailure('network session', describeStartupError(e));
    } finally {
      zeroizeBytes(secret);
    }
  }
}

Future<PopcornRustBridge> startup() async {
  if (!RustLib.instance.initialized) {
    try {
      await RustLib.init(
        externalLibrary: Platform.isIOS
            ? ExternalLibrary.process(iKnowHowToUseIt: true)
            : null,
      );
    } on ArgumentError catch (e) {
      if (Platform.environment.containsKey('FLUTTER_TEST')) {
        return InMemoryPopcornBridge();
      }
      throw StartupFailure('native library', describeStartupError(e));
    } catch (e) {
      throw StartupFailure('native library', describeStartupError(e));
    }
  }
  final keys = PlatformKeys();
  try {
    return await LiveFfiPopcornBridge.connect(
      initialize: keys.initialize,
      bindings: NativeApi.new,
      keys: keys,
    );
  } on StartupFailure {
    rethrow;
  } catch (e) {
    throw StartupFailure('initial snapshot', describeStartupError(e));
  }
}

class NativeApi implements MobileFfiApi, NativeSync {
  @override
  int days = 7;
  late CompanionState _state;
  @override
  Future<void> networkChange() => rust.networkChange();
  Future<String> _classify(
    Uint8List bytes,
    rust.QrClassification expected,
  ) async {
    final token = base64Encode(bytes);
    if (await rust.decodeAndClassifyQr(qrBytesOrB64: token) != expected) {
      throw const FormatException('Wrong QR purpose');
    }
    return token;
  }

  @override
  Future<void> pair(DelegationHandle handle, Uint8List qr) async {
    await rust.pairMobileAdminRemote(
      qrPayload: await _classify(qr, rust.QrClassification.mobileAdminRemote),
      keystoreAlias: handle.alias,
      peerAddr: '',
    );
  }

  @override
  Future<void> redeem(Uint8List qr) async {
    final token = await _classify(qr, rust.QrClassification.inviteTicket);
    final proof = await platform.invokeMethod<Uint8List>(
      'unlock',
      'Join Collective',
    );
    if (proof == null || proof.length != 32) {
      throw StateError('Biometric confirmation required.');
    }
    try {
      await rust.redeemInviteTicket(qrPayload: token, peerAddr: '');
      await rust.completeInviteAdmission(biometricProofToken: proof);
    } finally {
      zeroizeBytes(proof);
    }
  }

  @override
  Future<Reply> execute(
    DelegationHandle handle,
    Command command, {
    required Duration? offlineTtl,
  }) async {
    final action = command.action;
    final proof = action.requiresBiometrics
        ? await platform.invokeMethod<Uint8List>('unlock', action.name)
        : Uint8List(0);
    if (proof == null || action.requiresBiometrics && proof.length != 32) {
      throw StateError('Biometric confirmation required.');
    }
    try {
      if (action == BiometricAction.promoteToAdminDevice) {
        await rust.promoteToAdminDevice(
          biometricProofToken: proof,
          recoveryPhrase24Words: command.value,
        );
        return applied;
      }
      if (action == BiometricAction.configureWebhook) {
        await rust.configureWebhook(
          nodeId: command.nodeId,
          webhookUrl: command.value.trim(),
        );
        return applied;
      }
      final result = await rust.executeRemoteCommand(
        nodeId: command.nodeId,
        nodeOnline: _state.node(command.nodeId).online,
        nowUnix: DateTime.now().millisecondsSinceEpoch ~/ 1000,
        command: rust.Command(
          action: action == BiometricAction.pause2h
              ? rust.Action.pause2H
              : rust.Action.values.byName(action.name),
          value: command.value,
          collective: command.collective,
          sha256:
              _state.requests
                  .where((r) => r.id == command.value)
                  .firstOrNull
                  ?.sha256 ??
              '',
          count: command.count,
          overrideClaim: command.overrideClaim,
          biometricProofToken: proof,
        ),
      );
      return (
        delivery: result.pending ? Delivery.pending : Delivery.applied,
        ticket: result.ticket,
      );
    } finally {
      zeroizeBytes(proof);
    }
  }

  @override
  Future<CompanionState> snapshot(
    DelegationHandle handle, {
    required bool preferWifi,
    required int cacheBudget,
  }) async {
    final period = days;
    final s = await rust.snapshot(days: period);
    if (s.cacheBudgetBytes != cacheBudget) {
      throw StateError('Invalid Rust cache budget');
    }
    final result = decodeSnapshot(s, period);
    if (period == days) _state = result;
    return result;
  }
}

typedef Json = Map<String, dynamic>;
List<String> _strings(dynamic v) => List<String>.from(v ?? []);
List<Json> _rows(dynamic v) => List<Json>.from(v ?? []);
EndpointSummary _endpoint(Json e) => EndpointSummary(
  e['model'],
  e['revision'],
  e['collective'],
  e['node'],
  e['target'],
  e['bindingId'],
  e['canary'],
  e['filtered'],
);
int _gib(dynamic bytes) =>
    ((bytes ?? 0) as num).toDouble().ceil() ~/ 1073741824;
String _time(int minute) =>
    '${(minute ~/ 60 % 24).toString().padLeft(2, "0")}:${(minute % 60).toString().padLeft(2, "0")}';

OwnNode _node(Json n) {
  final Json d = n['data'];
  final Json? run = d['running'];
  final targets = _rows(d['targets']);
  final t =
      targets.where((v) => v['id'] == run?['target_id']).firstOrNull ??
      targets.firstOrNull ??
      <String, dynamic>{};
  final online = n['online'] as bool;
  final name = t['label'] ?? run?['target_id'] ?? 'Unavailable';
  final target = ComputeTargetStatus(
    name,
    _gib(run?['vram_total_bytes'] ?? t['vram_bytes']),
    _gib(run?['vram_reserve_bytes'] ?? t['reserve_bytes']),
    weights: _gib(run?['vram_used_bytes']),
    endpoint: run == null
        ? null
        : EndpointSummary(
            run['model'],
            '',
            run['collective'],
            n['name'],
            name,
            run['binding_id'],
            '',
            false,
          ),
    requester: run?['requester'] ?? '',
    harness: run?['harness'] ?? 'Node',
    speed: (run?['tok_s'] ?? 0).toDouble(),
    tokens: run?['tokens_out'] ?? 0,
    elapsed: '${(run?['elapsed_s'] ?? 0).toStringAsFixed(1)} s',
    wait: '${run?['wait_slot'] ?? 0}',
  );
  final node = OwnNode(
    n['id'],
    d['node_alias'] ?? n['name'],
    online ? target : target.free,
    _gib(d['storage_used_bytes']),
    _gib(d['storage_quota_bytes']),
    _strings(d['installed']),
    _strings(d['allowed']),
    _strings(d['blocked']),
    online: online,
  );
  node.forecast = (n['forecast'] as num?)?.toDouble();
  final windows = _rows(d['quiet_hours']?['windows']);
  final window = windows.firstOrNull;
  node.quiet = window == null
      ? 'Not configured'
      : '${_time(window["start_minute"])} – ${_time(window["end_minute"])}';
  node.profile = switch (t['sharing_profile']) {
    'manual' => 'Manual',
    'dedicated' => 'Dedicated',
    _ => 'Auto',
  };
  node.paused = d['paused'] == true;
  node.webhook = WebhookConfig(d['webhook'] ?? '');
  return node;
}

HeatmapSlot _slot(dynamic percent) => switch (percent) {
  null => HeatmapSlot.idle,
  num v when v >= 75 => HeatmapSlot.high,
  num v when v >= 40 => HeatmapSlot.mid,
  num v when v > 0 => HeatmapSlot.low,
  _ => HeatmapSlot.idle,
};
double _hours(Json usage, String kind) {
  final totals = usage['totals']?[kind];
  return ((totals?['contributed']?['gpu_seconds'] ?? 0) +
          (totals?['consumed']?['gpu_seconds'] ?? 0)) /
      3600;
}

UsageSummary _usage(Json usage, int period) {
  final List days = usage['days'] ?? [];
  final List mobile = usage['mobile'] ?? [];
  final available = days.length == period;
  final today = DateTime.now();
  final List<DayUsage> history = [];
  for (int i = 0; i < period; i++) {
    final date = DateTime(today.year, today.month, today.day - period + i + 1);
    final List values = available ? days[i] : [0, 0];
    final List slots = mobile.length == 7
        ? mobile[date.weekday - 1]
        : List.filled(12, null);
    history.add((
      day: period == 7
          ? const [
              'Mon',
              'Tue',
              'Wed',
              'Thu',
              'Fri',
              'Sat',
              'Sun',
            ][date.weekday - 1]
          : '${date.month}/${date.day}',
      contributed: (values[0] as num).toDouble(),
      consumed: (values[1] as num).toDouble(),
      slots: slots.map(_slot).toList(),
    ));
  }
  final List<Run> runs = [];
  for (final r in _rows(usage['recent_runs'])) {
    final end = DateTime.fromMillisecondsSinceEpoch(
      (r['ended_at_unix'] as int) * 1000,
    );
    runs.add((
      model: r['model_id'] as String,
      when: _time(end.hour * 60 + end.minute),
      outcome: (r['outcome'] ?? '').toString().replaceAll('_', ' '),
      tokens: (r['output_tokens'] ?? 0) as int,
    ));
  }
  final List? confirmed = usage['confirmed'];
  return UsageSummary(
    history,
    _hours(usage, 'pending'),
    _hours(usage, 'disputed'),
    runs,
    available: available,
    confirmed: confirmed?.cast<num>().map((n) => n.toDouble()).toList(),
  );
}

CompanionState decodeSnapshot(rust.MobileSnapshot s, int period) {
  final rows = _rows(jsonDecode(s.nodesJson));
  final Json data =
      (rows.where((r) => r['online'] == true).firstOrNull ??
          rows.firstOrNull)?['data'] ??
      <String, dynamic>{};
  final summary = _usage(data['usage'] ?? <String, dynamic>{}, period);
  final state = CompanionState(
    rows.map(_node).toList(),
    [
      if (s.collective.isNotEmpty)
        CollectiveSummary(
          s.collective,
          s.members.length + 1,
          rows.length,
          s.members,
        ),
    ],
    _rows(data['endpoints']).map(_endpoint).toList(),
    [
      for (final r in _rows(data['requests']))
        ModelRequestItem(
          r['id'],
          r['model'],
          s.collective,
          r['gb'],
          claims: r['claims'] ?? 0,
          desired: r['desired'] ?? 1,
          outgoing: r['outgoing'] ?? false,
          sha256: r['sha256'] ?? '',
        )..acceptedBy.addAll(_strings(r['acceptedBy'])),
    ],
    summary,
    role: s.role == null ? null : MobileAuthRole.values.byName(s.role!),
    cacheBytes: s.cacheUsedBytes,
    directPeer: s.directPeer,
  );
  for (final p in jsonDecode(s.pendingJson)) {
    state.pending.add(
      PendingIntent(
        Command(
          p[0],
          BiometricAction.values.byName(
            p[1] == 'UpdateQuietHours'
                ? 'updateQuietHours'
                : 'acceptModelRequest',
          ),
          value: p[2],
        ),
        DateTime.fromMillisecondsSinceEpoch((p[3] as int) * 1000),
      ),
    );
  }
  return state;
}
