enum MobileAuthRole {
  adminRemoteDelegation(Duration(days: 90)),
  promotedAdminDevice(null);

  const MobileAuthRole(this.renewal);
  final Duration? renewal;
}

enum BiometricAction {
  promoteToAdminDevice,
  revokeNodeDelegation,
  issueInviteTicket,
  voteRosterRemoval,
  stopNow,
  pause2h,
  resume,
  updateQuietHours,
  acceptModelRequest,
  updateQuota,
  updateProfile,
  requestModel,
  configureWebhook;

  bool get requiresBiometrics => switch (this) {
    promoteToAdminDevice ||
    revokeNodeDelegation ||
    issueInviteTicket ||
    voteRosterRemoval => true,
    _ => false,
  };
  bool get canQueue => this == updateQuietHours || this == acceptModelRequest;
}

enum Delivery { pending, applied }

enum HeatmapSlot {
  idle('Idle'),
  low('Low'),
  mid('Medium'),
  high('High'),
  quiet('Quiet Hours');

  const HeatmapSlot(this.label);
  final String label;
}

class WebhookConfig {
  WebhookConfig(String value)
    : url = value.trim().isEmpty ? null : Uri.tryParse(value.trim()) {
    if (value.trim().isNotEmpty &&
        (url == null ||
            url!.scheme != 'https' ||
            url!.host.isEmpty ||
            url!.userInfo.isNotEmpty ||
            url!.hasFragment)) {
      throw const FormatException(
        'Enter an HTTPS webhook URL or leave it empty.',
      );
    }
  }
  final Uri? url;
}

abstract final class ThinCacheBudget {
  static const bytes = 16 * 1024 * 1024;
}

class Command {
  const Command(
    this.nodeId,
    this.action, {
    this.value = '',
    this.overrideClaim = false,
    this.collective = '',
    this.count = 1,
  });
  final String nodeId, value, collective;
  final int count;
  final BiometricAction action;
  final bool overrideClaim;
}

class PendingIntent {
  PendingIntent(this.command, this.created) {
    if (!command.action.canQueue) {
      throw StateError('This action cannot be queued offline.');
    }
  }
  final Command command;
  final DateTime created;
  static const ttl = Duration(minutes: 15);
  DateTime get expires => created.add(ttl);
  String remaining(DateTime now) {
    final minutes = (expires.difference(now).inMilliseconds / 60000)
        .ceil()
        .clamp(0, 15);
    return minutes == 0 ? 'Expired' : 'Pending delivery · $minutes min left';
  }

  bool expired(DateTime now) => !now.isBefore(expires);
}

class CollectiveSummary {
  const CollectiveSummary(
    this.name,
    this.members,
    this.nodes, [
    this.memberIds = const [],
  ]);
  final List<String> memberIds;
  final String name;
  final int members, nodes;
}

class EndpointSummary {
  const EndpointSummary(
    this.model,
    this.revision,
    this.collective,
    this.node,
    this.target,
    this.bindingId,
    this.canary,
    this.filtered,
  );
  final String model, revision, collective, node, target, bindingId, canary;
  final bool filtered;
  String get path => '/e/$bindingId/v1';
}

class ComputeTargetStatus {
  const ComputeTargetStatus(
    this.name,
    this.total,
    this.reserve, {
    this.weights = 0,
    this.kv = 0,
    this.endpoint,
    this.requester = '',
    this.harness = '',
    this.speed = 0,
    this.tokens = 0,
    this.elapsed = '',
    this.wait = '',
  });
  final String name, requester, harness, elapsed, wait;
  final int total, reserve, weights, kv, tokens;
  final double speed;
  final EndpointSummary? endpoint;
  int get active => weights + kv;
  ComputeTargetStatus get free => ComputeTargetStatus(name, total, reserve);
}

typedef DayUsage = ({
  String day,
  double contributed,
  double consumed,
  List<HeatmapSlot> slots,
});
typedef Run = ({String model, String when, String outcome, int tokens});

class UsageSummary {
  UsageSummary(
    this.days,
    this.pending,
    this.disputed,
    this.runs, {
    this.available = true,
    this.confirmed,
  }) {
    if (![7, 30, 90].contains(days.length) ||
        days.any((d) => d.slots.length != 12)) {
      throw ArgumentError('Expected 7, 30 or 90 days of 12 two-hour buckets.');
    }
  }
  final bool available;
  final List<double>? confirmed;
  final List<DayUsage> days;
  final double pending, disputed;
  final List<Run> runs;
  double get contributed =>
      confirmed?.first ?? days.fold(0.0, (a, d) => a + d.contributed);
  double get consumed =>
      confirmed?.last ?? days.fold(0.0, (a, d) => a + d.consumed);
}

class ModelRequestItem {
  ModelRequestItem(
    this.id,
    this.model,
    this.collective,
    this.gb, {
    this.sha256 = '',
    this.claims = 0,
    this.desired = 1,
    this.outgoing = false,
  });
  final String id, model, collective, sha256;
  final int gb, desired;
  int claims;
  final bool outgoing;
  final acceptedBy = <String>{};
  bool get claimed => claims >= desired;
}

class OwnNode {
  OwnNode(
    this.id,
    this.name,
    this.target,
    this.used,
    this.quota,
    this.installed,
    this.allowed,
    this.blocked, {
    this.online = true,
  });
  final String id, name;
  ComputeTargetStatus target;
  bool online;
  bool paused = false;
  double? forecast;
  DateTime? pausedUntil;
  String quiet = '22:00 – 06:00', profile = 'Auto';
  int used, quota;
  final List<String> installed, allowed, blocked;
  WebhookConfig webhook = WebhookConfig('');
  bool get canStop => online && (target.active > 0 || target.endpoint != null);
}

class CompanionState {
  CompanionState(
    this.nodes,
    this.collectives,
    this.endpoints,
    this.requests,
    this.usage, {
    this.role = MobileAuthRole.adminRemoteDelegation,
    this.directPeer = false,
    this.cacheBytes = 0,
  });
  final List<OwnNode> nodes;
  final List<CollectiveSummary> collectives;
  final List<EndpointSummary> endpoints;
  final List<ModelRequestItem> requests;
  final bool directPeer;
  UsageSummary usage;
  MobileAuthRole? role;
  final int cacheBytes;
  final pending = <PendingIntent>[];
  final Map<String, String> notices = {};
  OwnNode node(String id) => nodes.firstWhere((n) => n.id == id);
}
