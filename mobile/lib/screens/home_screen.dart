import 'common.dart';
import 'sheets.dart';
import '../bridge/popcorn_bridge.dart';

class HomeScreen extends StatelessWidget {
  const HomeScreen({super.key});
  @override
  Widget build(BuildContext context) {
    final a = context.app,
        c = context.colors,
        n = a.node,
        t = n.target,
        e = t.endpoint;
    final paused = n.paused || n.pausedUntil != null;
    final preview = a.bridge;
    return page([
      SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        child: Row(
          spacing: 8,
          children: [
            for (final item in a.data.nodes)
              Semantics(
                selected: item == n,
                child: TextButton(
                  onPressed: () => a.select(item.id),
                  style: TextButton.styleFrom(
                    backgroundColor: item == n ? c.selected : c.panel,
                    foregroundColor: item == n ? c.onKey : c.ink,
                    padding: const EdgeInsets.fromLTRB(8, 6, 16, 6),
                  ),
                  child: Row(
                    spacing: 8,
                    children: [
                      Container(
                        width: 34,
                        height: 34,
                        alignment: Alignment.center,
                        decoration: BoxDecoration(
                          color: c.tile,
                          borderRadius: BorderRadius.circular(10),
                        ),
                        child: (item.id == 'mini' ? Glyph.mini : Glyph.desktop)
                            .icon(PopcornColors.tileInk),
                      ),
                      Text(item.name, style: strong),
                    ],
                  ),
                ),
              ),
          ],
        ),
      ),
      if (n.forecast case final double probability)
        Text(
          'Availability in one hour · ${(100 * probability).round()}%',
          style: mono(),
        ),
      if (!n.online)
        Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            color: c.amberSoft,
            borderRadius: BorderRadius.circular(12),
          ),
          child: stack([
            Text('Offline / Sleeping', style: strong.copyWith(color: c.amber)),
            const Text(
              'Quiet Hours and Model Requests can wait for up to 15 minutes. Stop Now is never queued.',
            ),
          ], 4),
        ),
      Semantics(
        container: true,
        label: 'Live Running Inference',
        child: panel(context, [
          Wrap(
            spacing: 8,
            runSpacing: 4,
            children: [
              tag(
                context,
                !n.online
                    ? 'Unavailable'
                    : paused
                    ? 'Paused'
                    : e != null
                    ? 'Running now'
                    : 'VRAM free',
                n.online && e != null ? Tone.ok : Tone.neutral,
              ),
              if (e != null)
                Text(e.path, style: mono().copyWith(color: c.blue)),
            ],
          ),
          stack([
            Text(e?.model ?? n.name, style: large),
            hint(
              context,
              e == null
                  ? t.name
                  : 'Serving ${t.requester} (${e.collective}) via ${t.harness} · ${t.name}',
            ),
          ], 4),
          if (e != null)
            metrics(context, {
              'Decode speed':
                  '${t.speed.toStringAsFixed(t.speed % 1 == 0 ? 0 : 1)} tok/s',
              'Tokens out': '${t.tokens}',
              'Elapsed': t.elapsed,
              'Wait slot': t.wait,
            }),
          Row(
            spacing: 8,
            children: [
              Expanded(
                child: secondary(
                  context,
                  paused ? 'Resume' : 'Pause 2h',
                  n.online
                      ? () => a.run(
                          context,
                          paused
                              ? BiometricAction.resume
                              : BiometricAction.pause2h,
                        )
                      : null,
                ),
              ),
              Expanded(
                child: FilledButton(
                  style: FilledButton.styleFrom(
                    backgroundColor: PopcornColors.stop,
                    disabledBackgroundColor: PopcornColors.stop.withValues(
                      alpha: .45,
                    ),
                    disabledForegroundColor: Colors.white,
                  ),
                  onPressed: n.canStop
                      ? () => a.run(context, BiometricAction.stopNow)
                      : null,
                  child: const Text('Stop Now'),
                ),
              ),
            ],
          ),
          stack([
            Text('VRAM · ${t.active} / ${t.total} GiB active', style: mono()),
            track([
              (t.weights, PopcornColors.fill),
              (t.kv, c.ok),
              (t.total - t.active - t.reserve, c.key),
              (t.reserve, c.amber),
            ]),
            Text(
              '${t.weights} weights · ${t.kv} KV · ${t.reserve} GiB reserved',
              style: mono(11.5, 500).copyWith(color: c.muted),
            ),
          ]),
        ], hero: true),
      ),
      if (a.pending.isNotEmpty)
        panel(context, [
          for (final p in a.pending) ...[
            tag(context, p.remaining(a.bridge.now), Tone.amber),
            Text(
              p.command.action == BiometricAction.updateQuietHours
                  ? 'Quiet Hours · ${p.command.value}'
                  : 'Accept & Download · ${a.data.requests.where((r) => r.id == p.command.value).firstOrNull?.model ?? p.command.value}',
            ),
          ],
        ]),
      if (a.data.notices[n.id] case final String notice)
        Text(notice, style: strong),
      group(context, [
        ListTile(
          title: const Text('Quiet Hours'),
          trailing: Text(n.quiet, style: mono()),
          onTap: () => quietSheet(context),
        ),
        ListTile(
          title: const Text('Sharing Profile'),
          trailing: DropdownButton<String>(
            value: n.profile,
            icon: RotatedBox(
              quarterTurns: 1,
              child: Glyph.next.icon(c.muted, 18),
            ),
            underline: const SizedBox.shrink(),
            items: [
              for (final p in ['Auto', 'Dedicated', 'Manual'])
                DropdownMenuItem(
                  value: p,
                  child: Text(p, style: control),
                ),
            ],
            onChanged: n.online
                ? (v) =>
                      a.run(context, BiometricAction.updateProfile, value: v!)
                : null,
          ),
        ),
        if (preview is InMemoryPopcornBridge)
          SwitchListTile(
            title: const Text('Preview online'),
            value: n.online,
            onChanged: (v) => preview.setOnline(n.id, v),
          ),
      ]),
      stack([
        Text('My Collectives', style: title),
        group(context, [
          for (final g in a.data.collectives)
            ListTile(
              title: Text(g.name),
              subtitle: Text(
                '${g.members} Members · ${g.nodes} Nodes',
                style: mono(),
              ),
              trailing: Glyph.qr.icon(c.muted),
              onTap: () => qrSheet(context, g.name),
            ),
        ]),
      ]),
      hint(context, 'Phones administer Nodes and never serve local inference'),
    ]);
  }
}
