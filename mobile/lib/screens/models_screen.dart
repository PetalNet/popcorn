import 'common.dart';
import 'sheets.dart';

class ModelsScreen extends StatefulWidget {
  const ModelsScreen({super.key});
  @override
  State<ModelsScreen> createState() => _ModelsScreenState();
}

class _ModelsScreenState extends State<ModelsScreen> {
  double? draft;
  @override
  Widget build(BuildContext context) {
    final a = context.app, n = a.node, c = context.colors;
    final quota = draft?.round() ?? n.quota;
    final full = n.used >= quota;
    return page([
      panel(context, [
        Text('Model Storage Quota', style: large),
        hint(context, '${n.name} · Choose a Node on Home'),
        Text('${n.used} / $quota GB', style: mono(21, 700)),
        SliderTheme(
          data: SliderTheme.of(context).copyWith(padding: EdgeInsets.zero),
          child: Slider(
            value: quota.clamp(0, 120).toDouble(),
            max: 120,
            divisions: 120,
            onChanged: n.online ? (v) => setState(() => draft = v) : null,
            onChangeEnd: (v) async {
              await a.run(
                context,
                BiometricAction.updateQuota,
                value: v.round().toString(),
              );
              if (mounted) setState(() => draft = null);
            },
          ),
        ),
        track([
          (n.used, full ? c.danger : PopcornColors.fill),
          (quota - n.used, c.selected),
          (120 - (full ? n.used : quota), c.key),
        ]),
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            Text('0 GB', style: mono()),
            Text('120 GB', style: mono()),
          ],
        ),
        if (full) tag(context, 'Quota reached', Tone.danger),
      ], hero: true),
      stack([
        Text('Model Requests', style: title),
        for (final r in a.data.requests.where((r) => !r.outgoing))
          request(context, r),
        if (!a.data.requests.any((r) => !r.outgoing))
          hint(context, 'No incoming Model Requests'),
        FilledButton(
          onPressed: n.online ? () => requestSheet(context) : null,
          child: const Text('Request Model from Collective'),
        ),
        for (final r in a.data.requests.where((r) => r.outgoing))
          ListTile(
            title: Text(r.model),
            subtitle: Text(
              '${r.collective} · ${r.claims}/${r.desired} Nodes',
              style: mono(),
            ),
            trailing: tag(context, 'Waiting', Tone.amber),
          ),
      ]),
      for (final (name, items, tone) in [
        ('Installed', n.installed, Tone.ok),
        ('Allowed', n.allowed, Tone.blue),
        ('Blocked', n.blocked, Tone.danger),
      ])
        stack([
          Text(name, style: title),
          if (items.isEmpty)
            hint(context, 'None')
          else
            group(context, [
              for (final item in items)
                ListTile(title: Text(item), trailing: tag(context, name, tone)),
            ]),
        ]),
    ]);
  }

  Widget request(BuildContext context, ModelRequestItem r) {
    final a = context.app, n = a.node;
    final pending = a.pending
        .where(
          (i) =>
              i.command.action == BiometricAction.acceptModelRequest &&
              i.command.value == r.id,
        )
        .firstOrNull;
    final claimed = r.claimed;
    void accept() => a.run(
      context,
      BiometricAction.acceptModelRequest,
      value: r.id,
      overrideClaim: claimed,
    );
    return SizedBox(
      width: double.infinity,
      child: panel(context, [
        stack([
          Text(r.model, style: strong),
          Text('${r.collective} · ${r.gb} GB', style: mono()),
        ], 4),
        if (r.acceptedBy.contains(n.id))
          tag(context, 'Applied · Accepted', Tone.ok)
        else if (pending != null)
          tag(context, pending.remaining(a.bridge.now), Tone.amber)
        else if (n.blocked.contains(r.model))
          tag(context, 'Blocked', Tone.danger)
        else if (claimed) ...[
          tag(
            context,
            'Already claimed (${r.claims}/${r.desired})',
            Tone.amber,
          ),
          secondary(context, 'Install anyway', accept),
        ] else
          FilledButton(
            onPressed: accept,
            child: const Text('Accept & Download'),
          ),
      ]),
    );
  }
}
