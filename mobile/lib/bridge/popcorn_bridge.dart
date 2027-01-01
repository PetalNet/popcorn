import 'dart:async';
import 'dart:convert';
import 'package:flutter/foundation.dart';
import 'package:local_auth/local_auth.dart';
import '../models/popcorn_models.dart';
import 'sample.dart';

abstract interface class BiometricGate {
  Future<bool> confirm(BiometricAction action);
}

class OsBiometricGate implements BiometricGate {
  @override
  Future<bool> confirm(BiometricAction action) async {
    try {
      return await LocalAuthentication().authenticate(
        localizedReason: switch (action) {
          BiometricAction.promoteToAdminDevice =>
            'Promote this phone to Admin Device',
          BiometricAction.revokeNodeDelegation => 'Revoke Node Delegation',
          BiometricAction.issueInviteTicket => 'Issue Invite Ticket',
          BiometricAction.voteRosterRemoval => 'Vote for Roster removal',
          _ => throw StateError('Unexpected biometric action'),
        },
        biometricOnly: true,
      );
    } catch (_) {
      return false;
    }
  }
}

enum KeyHardware { secureEnclave, strongBox }

typedef DelegationHandle = ({KeyHardware hardware, String alias});

abstract interface class HardwareKeystore {
  Future<DelegationHandle> delegationHandle();
}

class ThinCache {
  final _entries = <String, Uint8List>{};
  int _bytes = 0;
  int get bytes => _bytes;
  Uint8List? read(String key) {
    final data = _entries.remove(key);
    if (data != null) _entries[key] = data;
    return data?.asUnmodifiableView();
  }

  void put(String key, Uint8List data) {
    if (data.length > ThinCacheBudget.bytes) {
      throw ArgumentError('Entry exceeds 16 MiB');
    }
    _bytes -= _entries.remove(key)?.length ?? 0;
    while (_bytes + data.length > ThinCacheBudget.bytes) {
      _bytes -= _entries.remove(_entries.keys.first)!.length;
    }
    _entries[key] = Uint8List.fromList(data);
    _bytes += data.length;
  }
}

typedef Reply = ({Delivery delivery, Uint8List? ticket});
const Reply applied = (delivery: Delivery.applied, ticket: null);

abstract class PopcornRustBridge extends ChangeNotifier {
  PopcornRustBridge(this._state, this._gate);
  CompanionState _state;
  CompanionState get state => _state;
  final BiometricGate _gate;
  int get cacheBytes => state.cacheBytes;
  bool get preview => false;
  Future<void> refresh();
  Future<void> pair(Uint8List bytes);
  Future<void> redeem(Uint8List bytes);
  Future<void> rollup(int days);
  Future<void> networkChange() async {}
  DateTime get now => DateTime.now();
  bool get nativeBiometrics => false;
  Future<Reply> send(Command command) async {
    final action = command.action;
    if (action == BiometricAction.configureWebhook) {
      WebhookConfig(command.value);
    }
    if ((action == BiometricAction.issueInviteTicket ||
            action == BiometricAction.voteRosterRemoval) &&
        !state.collectives.any((g) => g.name == command.collective)) {
      throw StateError('Select a Collective.');
    }
    void validate() {
      if (action == BiometricAction.voteRosterRemoval &&
          !state.collectives.any(
            (g) =>
                g.name == command.collective &&
                g.memberIds.contains(command.value) &&
                command.value.trim().isNotEmpty,
          )) {
        throw StateError('Select a Member of this Collective.');
      }
      if (!state.nodes.any((n) => n.id == command.nodeId)) {
        throw StateError('Node unavailable.');
      }
      final node = state.node(command.nodeId);
      if (state.role == null) throw StateError('Pair this phone first.');
      if (!node.online && !action.canQueue) {
        throw StateError('Offline / Sleeping');
      }
      if (action == BiometricAction.stopNow && !node.canStop) {
        throw StateError('VRAM free');
      }
      if (action.requiresBiometrics &&
          action != BiometricAction.promoteToAdminDevice &&
          state.role != MobileAuthRole.promotedAdminDevice) {
        throw StateError('Promote to Admin Device first.');
      }
    }

    validate();
    if (action.requiresBiometrics && !nativeBiometrics) {
      if (!await _gate.confirm(action)) {
        throw StateError('Biometric confirmation required.');
      }
      validate();
    }
    final reply = await _dispatch(command);
    if (reply.delivery == Delivery.pending && !action.canQueue) {
      throw StateError('Invalid pending command.');
    }
    if (action == BiometricAction.issueInviteTicket &&
        reply.ticket?.length != 146) {
      throw StateError('Invalid Invite Ticket.');
    }
    return reply;
  }

  Future<Reply> _dispatch(Command command);
}

abstract interface class NativeSync {
  Future<void> redeem(Uint8List qr);
  Future<void> networkChange();
  set days(int days);
}

abstract interface class MobileFfiApi {
  Future<CompanionState> snapshot(
    DelegationHandle handle, {
    required bool preferWifi,
    required int cacheBudget,
  });
  Future<Reply> execute(
    DelegationHandle handle,
    Command command, {
    required Duration? offlineTtl,
  });
  Future<void> pair(DelegationHandle handle, Uint8List qr);
}

class LiveFfiPopcornBridge extends PopcornRustBridge {
  static Future<LiveFfiPopcornBridge> connect({
    required Future<void> Function() initialize,
    required MobileFfiApi Function() bindings,
    required HardwareKeystore keys,
  }) async {
    await initialize();
    final api = bindings();
    final initial = await _snapshot(api, keys);
    return LiveFfiPopcornBridge(api, keys, initial);
  }

  static Future<CompanionState> _snapshot(
    MobileFfiApi api,
    HardwareKeystore keys,
  ) async {
    final state = await api.snapshot(
      await keys.delegationHandle(),
      preferWifi: true,
      cacheBudget: ThinCacheBudget.bytes,
    );
    if (state.cacheBytes < 0 || state.cacheBytes > ThinCacheBudget.bytes) {
      throw StateError('Invalid thin cache size');
    }
    return state;
  }

  LiveFfiPopcornBridge(this._api, this._keys, CompanionState initial)
    : super(initial, OsBiometricGate());
  final MobileFfiApi _api;
  final HardwareKeystore _keys;
  int _generation = 0;
  @override
  bool get nativeBiometrics => _api is NativeSync;
  @override
  Future<void> redeem(Uint8List bytes) async {
    await (_api as NativeSync).redeem(bytes);
    _refreshLater();
  }

  @override
  Future<void> networkChange() => (_api as NativeSync).networkChange();
  @override
  Future<void> rollup(int days) async {
    (_api as NativeSync).days = days;
    await refresh();
  }

  void _refreshLater() {
    unawaited(
      Future<void>(() async {
        try {
          await refresh();
        } catch (_) {
          /* The periodic sync reports ongoing failures. */
        }
      }),
    );
  }

  @override
  Future<void> refresh() async {
    final generation = ++_generation;
    final result = await _snapshot(_api, _keys);
    if (generation == _generation) {
      _state = result;
      notifyListeners();
    }
  }

  @override
  Future<void> pair(Uint8List bytes) async {
    if (bytes.length != 146) throw const FormatException('Expected 146 bytes.');
    await _api.pair(await _keys.delegationHandle(), bytes);
    _refreshLater();
  }

  @override
  Future<Reply> _dispatch(Command command) async {
    final result = await _api.execute(
      await _keys.delegationHandle(),
      command,
      offlineTtl: command.action.canQueue ? PendingIntent.ttl : null,
    );
    _refreshLater();
    return result;
  }
}

class InMemoryPopcornBridge extends PopcornRustBridge {
  InMemoryPopcornBridge({BiometricGate? gate, DateTime Function()? clock})
    : _now = clock ?? DateTime.now,
      super(sampleState(), gate ?? OsBiometricGate());
  final cache = ThinCache();
  @override
  DateTime get now => _now();
  @override
  Future<void> rollup(int days) async {
    final u = sampleState().usage;
    state.usage = UsageSummary(
      [for (int i = 0; i < days; i++) u.days[i % 7]],
      u.pending,
      u.disputed,
      u.runs,
    );
    notifyListeners();
  }

  final _tickets = <String, String>{};
  @override
  Future<void> redeem(Uint8List bytes) async {
    final group = _tickets.remove(base64Encode(bytes));
    if (group == null) {
      throw const FormatException('Expected an unused preview Invite Ticket.');
    }
    for (final n in state.nodes) {
      state.notices[n.id] = 'Invite Ticket redeemed · $group';
    }
    notifyListeners();
  }

  @override
  int get cacheBytes => cache.bytes;
  final DateTime Function() _now;
  int _serial = 0;
  @override
  bool get preview => true;
  @override
  Future<void> pair(Uint8List bytes) async {
    if (bytes.length != 146 ||
        !ascii
            .decode(bytes, allowInvalid: true)
            .startsWith('POPCORN-PREVIEW-MOBILE-')) {
      throw const FormatException(
        'Sample data only. Live pairing needs Rust bindings.',
      );
    }
    state.role = MobileAuthRole.adminRemoteDelegation;
    notifyListeners();
  }

  Future<void> setOnline(String id, bool online) async {
    final node = state.node(id)..online = online;
    if (!online) node.target = node.target.free;
    await refresh();
    notifyListeners();
  }

  @override
  Future<void> refresh() async {
    var changed = false;
    final now = _now();
    for (final n in state.nodes) {
      if (n.pausedUntil != null && !now.isBefore(n.pausedUntil!)) {
        n.pausedUntil = null;
        changed = true;
      }
    }
    for (final intent in state.pending.toList()) {
      final cmd = intent.command;
      if (intent.expired(now)) {
        state.notices[cmd.nodeId] = 'Expired · 15 minutes elapsed';
      } else if (state.node(cmd.nodeId).online) {
        try {
          _apply(cmd);
          state.notices[cmd.nodeId] = 'Applied';
        } on StateError catch (e) {
          state.notices[cmd.nodeId] = 'Not applied · ${e.message}';
        }
      } else {
        continue;
      }
      state.pending.remove(intent);
      changed = true;
    }
    if (changed || state.pending.isNotEmpty) notifyListeners();
  }

  @override
  Future<Reply> _dispatch(Command command) async {
    final n = state.node(command.nodeId);
    if (!n.online) {
      final intent = PendingIntent(command, _now());
      state.pending.removeWhere(
        (p) =>
            p.command.nodeId == n.id &&
            p.command.action == command.action &&
            (command.action == BiometricAction.updateQuietHours ||
                p.command.value == command.value),
      );
      state.pending.add(intent);
      state.notices.remove(n.id);
      notifyListeners();
      return (delivery: Delivery.pending, ticket: null);
    }
    final result = _apply(command);
    notifyListeners();
    return result;
  }

  Reply _apply(Command cmd) {
    final n = state.node(cmd.nodeId);
    final value = cmd.value;
    switch (cmd.action) {
      case BiometricAction.stopNow:
        n.target = n.target.free;
      case BiometricAction.pause2h:
        n.target = n.target.free;
        n.pausedUntil = _now().add(const Duration(hours: 2));
      case BiometricAction.resume:
        n.pausedUntil = null;
      case BiometricAction.updateQuietHours:
        n.quiet = value;
      case BiometricAction.updateProfile:
        n.profile = value;
      case BiometricAction.updateQuota:
        n.quota = int.parse(value).clamp(0, 120);
      case BiometricAction.configureWebhook:
        n.webhook = WebhookConfig(value);
      case BiometricAction.promoteToAdminDevice:
        state.role = MobileAuthRole.promotedAdminDevice;
      case BiometricAction.revokeNodeDelegation:
        state.role = null;
        state.pending.clear();
      case BiometricAction.issueInviteTicket:
        final ticket = Uint8List.fromList(
          ascii.encode(
            'POPCORN-PREVIEW-INVITE-${++_serial}'.padRight(146, '0'),
          ),
        );
        _tickets[base64Encode(ticket)] = cmd.collective;
        return (delivery: Delivery.applied, ticket: ticket);
      case BiometricAction.voteRosterRemoval:
        state.notices[n.id] = 'Roster vote recorded · $value';
      case BiometricAction.acceptModelRequest:
        final r = state.requests.firstWhere(
          (r) => r.id == value && !r.outgoing,
          orElse: () => throw StateError('Model Request unavailable'),
        );
        if (r.acceptedBy.contains(n.id)) return applied;
        if (r.claimed && !cmd.overrideClaim) {
          throw StateError('Already claimed');
        }
        if (n.blocked.contains(r.model)) throw StateError('Blocked by policy');
        if (!n.installed.contains(r.model)) {
          if (n.used + r.gb > n.quota) {
            throw StateError('Exceeds Model Storage Quota');
          }
          n.used += r.gb;
          n.installed.add(r.model);
        }
        r.acceptedBy.add(n.id);
        r.claims++;
      case BiometricAction.requestModel:
        if (value.trim().isEmpty ||
            cmd.count < 1 ||
            !state.collectives.any((c) => c.name == cmd.collective)) {
          throw StateError('Choose a model and Collective.');
        }
        state.requests.add(
          ModelRequestItem(
            'out${++_serial}',
            value,
            cmd.collective,
            0,
            desired: cmd.count,
            outgoing: true,
          ),
        );
    }
    return applied;
  }
}
