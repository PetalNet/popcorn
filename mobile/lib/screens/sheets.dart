import 'dart:convert';
import 'dart:typed_data';

import 'package:mobile_scanner/mobile_scanner.dart';
import 'package:qr_flutter/qr_flutter.dart';

import 'common.dart';

void sheet(
  BuildContext context,
  String name,
  List<Widget> Function(BuildContext, StateSetter) content,
) {
  showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    builder: (context) => StatefulBuilder(
      builder: (context, update) => SingleChildScrollView(
        padding: EdgeInsets.fromLTRB(
          16,
          12,
          16,
          24 + MediaQuery.viewInsetsOf(context).bottom,
        ),
        child: SafeArea(
          top: false,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            spacing: 16,
            children: [
              Center(
                child: Container(
                  width: 38,
                  height: 4,
                  decoration: BoxDecoration(
                    color: context.colors.muted,
                    borderRadius: BorderRadius.circular(999),
                  ),
                ),
              ),
              Text(name, style: ui(18, 700)),
              ...content(context, update),
            ],
          ),
        ),
      ),
    ),
  );
}

void settingsSheet(BuildContext context) {
  final initial = context.app.node;
  var url = initial.webhook.url?.toString() ?? '';
  String? status;
  String phrase = '';
  String? collective, member;
  final targetId = initial.id;
  sheet(context, 'Settings', (context, update) {
    final a = context.app, c = context.colors;
    if (!a.data.nodes.any((n) => n.id == targetId)) {
      return [const Text('This Node is no longer available.')];
    }
    final members =
        a.data.collectives
            .where((g) => g.name == collective)
            .firstOrNull
            ?.memberIds ??
        <String>[];
    final admin = a.data.role == MobileAuthRole.promotedAdminDevice;
    return [
      SwitchListTile(
        contentPadding: EdgeInsets.zero,
        title: Text('Dark mode', style: strong),
        value: c.dark,
        onChanged: a.toggle,
      ),
      Text('Node Delegation', style: title),
      hint(
        context,
        admin
            ? 'Admin Device · OS biometrics required'
            : 'admin-remote · 90 days · Renewable',
      ),
      if (!admin && !a.bridge.preview)
        TextField(
          obscureText: true,
          autocorrect: false,
          enableSuggestions: false,
          enableIMEPersonalizedLearning: false,
          onChanged: (v) => phrase = v,
          decoration: const InputDecoration(
            labelText: '24-word recovery phrase',
          ),
        ),
      if (!admin)
        FilledButton(
          onPressed: () async {
            final result = await a.run(
              context,
              BiometricAction.promoteToAdminDevice,
              targetId: targetId,
              value: phrase.trim(),
            );
            if (result != null) phrase = '';
            if (context.mounted) {
              update(
                () => status = result == null
                    ? 'Promotion denied or Node offline.'
                    : 'Applied',
              );
            }
          },
          child: const Text('Promote to Admin Device'),
        ),
      if (admin)
        secondary(context, 'Revoke Node Delegation', () async {
          final result = await a.run(
            context,
            BiometricAction.revokeNodeDelegation,
            targetId: targetId,
          );
          if (context.mounted) {
            if (result != null) {
              Navigator.pop(context);
            } else {
              update(() => status = 'Revocation denied or Node offline.');
            }
          }
        }),
      if (admin) ...[
        const Divider(),
        Text('Roster removal', style: title),
        DropdownButtonFormField<String>(
          isExpanded: true,
          decoration: const InputDecoration(labelText: 'Collective'),
          items: [
            for (final g in a.data.collectives)
              DropdownMenuItem(
                value: g.name,
                child: Text(g.name, overflow: TextOverflow.ellipsis),
              ),
          ],
          onChanged: (v) => update(() {
            collective = v;
            member = null;
          }),
        ),
        DropdownButtonFormField<String>(
          key: ValueKey(collective),
          isExpanded: true,
          decoration: const InputDecoration(labelText: 'Member'),
          items: [
            for (final id in members)
              DropdownMenuItem(
                value: id,
                child: Text(id, overflow: TextOverflow.ellipsis),
              ),
          ],
          onChanged: (v) => update(() => member = v),
        ),
        if (member != null) Text(member!, style: mono()),
        secondary(
          context,
          'Vote Roster Removal',
          !members.contains(member)
              ? null
              : () async {
                  final result = await a.run(
                    context,
                    BiometricAction.voteRosterRemoval,
                    targetId: targetId,
                    collective: collective!,
                    value: member!,
                  );
                  if (context.mounted) {
                    update(
                      () => status = result == null
                          ? 'Vote denied.'
                          : 'Roster vote recorded.',
                    );
                  }
                },
        ),
      ],
      if (status != null) Text(status!, style: control),
      const Divider(),
      Text('Alerts from ${initial.name}', style: title),
      hint(
        context,
        'Optional self-hosted ntfy / UnifiedPush webhook. Leave empty to disable.',
      ),
      TextFormField(
        initialValue: url,
        keyboardType: TextInputType.url,
        autocorrect: false,
        onChanged: (v) => url = v,
        decoration: const InputDecoration(
          hintText: 'https://ntfy.example.org/topic',
        ),
      ),
      secondary(
        context,
        'Save webhook',
        a.data.node(targetId).online
            ? () async {
                try {
                  WebhookConfig(url);
                } on FormatException catch (e) {
                  update(() => status = e.message);
                  return;
                }
                final result = await a.run(
                  context,
                  BiometricAction.configureWebhook,
                  targetId: targetId,
                  value: url,
                );
                if (context.mounted) {
                  update(
                    () => status = result == null
                        ? 'Webhook could not be saved.'
                        : 'Webhook applied',
                  );
                }
              }
            : null,
      ),
      const Divider(),
      Text('Thin cache · Wi-Fi preferred', style: title),
      Text(
        '${(a.bridge.cacheBytes / 1048576).toStringAsFixed(2)} / 16 MiB',
        style: mono(),
      ),
      track([
        (a.bridge.cacheBytes, c.blue),
        (ThinCacheBudget.bytes - a.bridge.cacheBytes, c.key),
      ]),
    ];
  });
}

void quietSheet(BuildContext context) {
  final quiet = context.app.node.quiet;
  final hours = (quiet.contains(' – ') ? quiet : '22:00 – 06:00').split(' – ');
  TimeOfDay parse(String s) => TimeOfDay(
    hour: int.parse(s.split(':').first),
    minute: int.parse(s.split(':').last),
  );
  var start = parse(hours.first), end = parse(hours.last);
  String format(TimeOfDay t) =>
      '${t.hour.toString().padLeft(2, '0')}:${t.minute.toString().padLeft(2, '0')}';
  sheet(
    context,
    'Quiet Hours',
    (context, update) => [
      hint(context, 'Every day · ${context.app.node.name} local time'),
      for (final first in [true, false])
        ListTile(
          title: Text(first ? 'Starts' : 'Ends'),
          trailing: Text(format(first ? start : end), style: mono()),
          onTap: () async {
            final t = await showTimePicker(
              context: context,
              initialTime: first ? start : end,
            );
            if (t != null && context.mounted) {
              update(() {
                if (first) {
                  start = t;
                } else {
                  end = t;
                }
              });
            }
          },
        ),
      FilledButton(
        onPressed: start == end
            ? null
            : () async {
                final result = await context.app.run(
                  context,
                  BiometricAction.updateQuietHours,
                  value: '${format(start)} – ${format(end)}',
                );
                if (result != null && context.mounted) Navigator.pop(context);
              },
        child: const Text('Save Quiet Hours'),
      ),
    ],
  );
}

void requestSheet(BuildContext context) {
  final groups = context.app.data.collectives;
  String? collective = groups.firstOrNull?.name;
  String model = '';
  int count = 1;
  sheet(
    context,
    'Request Model',
    (context, update) => [
      DropdownButtonFormField<String>(
        initialValue: collective,
        items: [
          for (final g in groups)
            DropdownMenuItem(value: g.name, child: Text(g.name)),
        ],
        onChanged: (v) => update(() => collective = v),
      ),
      TextField(
        onChanged: (v) => update(() => model = v.trim()),
        decoration: const InputDecoration(hintText: 'Model and revision'),
      ),
      DropdownButtonFormField<int>(
        initialValue: count,
        items: [
          for (int i = 1; i <= 5; i++)
            DropdownMenuItem(
              value: i,
              child: Text('$i hosting ${i == 1 ? 'Node' : 'Nodes'}'),
            ),
        ],
        onChanged: (v) => count = v!,
      ),
      FilledButton(
        onPressed: model.isEmpty || collective == null
            ? null
            : () async {
                final result = await context.app.run(
                  context,
                  BiometricAction.requestModel,
                  value: model,
                  collective: collective!,
                  count: count,
                );
                if (result != null && context.mounted) Navigator.pop(context);
              },
        child: const Text('Send Model Request'),
      ),
    ],
  );
}

void qrSheet(BuildContext context, [String? groupName, bool pairNow = false]) {
  Uint8List? ticket;
  bool scanning = pairNow, busy = false, invite = false;
  String? error;
  final group = groupName ?? context.app.data.collectives.firstOrNull?.name;
  sheet(context, pairNow ? 'Pair a phone' : 'Pair or invite', (
    context,
    update,
  ) {
    final a = context.app;
    return [
      hint(
        context,
        invite && scanning
            ? 'Scan the invitation from your Collective.'
            : busy && scanning
            ? 'Approve this phone on your computer.'
            : 'On your computer, open Popcorn → Settings → Pair a phone. Scan the code here.',
      ),
      if (a.bridge.preview) tag(context, 'Sample data · Preview QR only'),
      if (scanning)
        SizedBox(
          height: 260,
          child: MobileScanner(
            onDetect: (capture) async {
              if (busy || !scanning || !context.mounted) return;
              var bytes =
                  switch (capture.barcodes.firstOrNull?.rawDecodedBytes) {
                    DecodedBarcodeBytes(:final bytes) => bytes,
                    DecodedVisionBarcodeBytes(:final bytes) => bytes,
                    _ => null,
                  };
              final token = capture.barcodes.firstOrNull?.rawValue;
              if (bytes?.length != 146 &&
                  token != null &&
                  (token.length == 195 || token.length == 196)) {
                try {
                  bytes = base64Url.decode(base64Url.normalize(token));
                } on FormatException {
                  bytes = null;
                }
              }
              if (bytes == null || bytes.length != 146) {
                update(() => error = 'Scan a Popcorn QR code.');
                return;
              }
              update(() {
                busy = true;
                error = null;
              });
              try {
                if (invite) {
                  await a.bridge.redeem(bytes);
                  if (context.mounted) {
                    message(
                      context,
                      'Invite Ticket redeemed · Collective admission confirmed',
                    );
                  }
                } else {
                  await a.bridge.pair(bytes);
                  if (context.mounted) message(context, 'Phone paired');
                }
                if (context.mounted) Navigator.pop(context);
              } catch (_) {
                if (context.mounted) {
                  update(() {
                    scanning = false;
                    busy = false;
                    error = invite ? 'Could not redeem this Invite Ticket.' : 'Couldn’t pair. Check your Wi-Fi and scan a new code from Settings.';
                  });
                }
              }
            },
          ),
        ),
      if (scanning)
        secondary(
          context,
          'Close camera',
          busy ? null : () => update(() => scanning = false),
        )
      else
        for (final redeem in [false, true])
          secondary(
            context,
            redeem ? 'Redeem Invite Ticket' : 'Pair Phone',
            busy
                ? null
                : () => update(() {
                    scanning = true;
                    invite = redeem;
                    ticket = null;
                    error = null;
                  }),
          ),
      if (group != null && a.data.role != null) ...[
        const Divider(),
        Text('Invite Ticket · $group', style: title),
        if (a.data.role != MobileAuthRole.promotedAdminDevice)
          hint(
            context,
            'Promote to Admin Device in Settings to issue an Invite Ticket.',
          ),
        FilledButton(
          onPressed:
              a.data.role != MobileAuthRole.promotedAdminDevice ||
                  busy ||
                  !a.node.online
              ? null
              : () async {
                  update(() {
                    busy = true;
                    scanning = false;
                    ticket = null;
                    error = null;
                  });
                  final result = await a.run(
                    context,
                    BiometricAction.issueInviteTicket,
                    collective: group,
                  );
                  if (context.mounted) {
                    update(() {
                      busy = false;
                      ticket = result?.ticket;
                      if (ticket == null) error = 'Invite Ticket denied.';
                    });
                  }
                },
          child: const Text('Issue Invite Ticket'),
        ),
        if (ticket != null)
          Center(
            child: QrImageView.withQr(
              qr: QrCode.fromUint8List(
                data: ticket!,
                errorCorrectLevel: QrErrorCorrectLevel.M,
              ),
              size: 244,
              padding: const EdgeInsets.all(20),
              backgroundColor: Colors.white,
            ),
          ),
      ],
      if (error != null)
        Text(error!, style: control.copyWith(color: context.colors.danger)),
    ];
  });
}
