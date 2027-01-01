import 'dart:math';
import 'common.dart';

class UsageScreen extends StatelessWidget {
  const UsageScreen({super.key});
  @override
  Widget build(BuildContext context) {
    final u = context.app.data.usage, c = context.colors;
    final peak = u.days.fold<double>(
      1,
      (v, d) => max(v, max(d.contributed, d.consumed)),
    );
    Widget cell(HeatmapSlot s) => Container(
      width: 12,
      height: 16,
      decoration: BoxDecoration(
        color: c.heat[s.index],
        borderRadius: BorderRadius.circular(4),
        border: s == HeatmapSlot.quiet
            ? Border.all(color: c.quietBorder)
            : null,
      ),
    );
    Widget legend(Widget swatch, String name) => Row(
      mainAxisSize: MainAxisSize.min,
      spacing: 4,
      children: [swatch, hint(context, name)],
    );
    Widget bar(double value, Color color) => Container(
      width: 10,
      height: 88 * value / peak,
      decoration: BoxDecoration(
        color: color,
        borderRadius: const BorderRadius.vertical(
          top: Radius.circular(4),
          bottom: Radius.circular(2),
        ),
      ),
    );
    final axis = mono(11.5, 500).copyWith(color: c.muted);
    return page([
      SegmentedButton<int>(
        showSelectedIcon: false,
        segments: [
          for (final days in [7, 30, 90])
            ButtonSegment(
              value: days,
              label: Text('${days}d', style: mono()),
            ),
        ],
        selected: {u.days.length},
        onSelectionChanged: (days) async {
          try {
            await context.app.bridge.rollup(days.single);
          } catch (_) {
            if (context.mounted) message(context, 'Could not load usage.');
          }
        },
      ),
      if (!u.available)
        const Text('Usage unavailable for this period.')
      else ...[
        panel(context, [
          Text('Confirmed Reciprocity', style: large),
          hint(
            context,
            'Paired Usage Receipts · Last ${u.days.length} days · GPU-h',
          ),
          metrics(context, {
            'Contributed': u.contributed.toStringAsFixed(1),
            'Consumed': u.consumed.toStringAsFixed(1),
            'Pending': u.pending.toStringAsFixed(1),
            'Disputed': u.disputed.toStringAsFixed(1),
          }),
        ], hero: true),
        panel(context, [
          Text('Activity Heatmap', style: title),
          hint(context, 'Served compute · Last week · Two-hour intervals'),
          stack([
            Row(
              children: [
                const SizedBox(width: 32),
                for (final h in ['00', '06', '12', '18'])
                  Expanded(child: Text(h, style: axis)),
              ],
            ),
            for (final d in u.days.skip(u.days.length - 7))
              Row(
                spacing: 4,
                children: [
                  SizedBox(width: 28, child: Text(d.day, style: axis)),
                  for (final (i, s) in d.slots.indexed)
                    Expanded(
                      child: Tooltip(
                        textStyle: mono().copyWith(
                          color: Theme.of(context).colorScheme.onInverseSurface,
                        ),
                        message: '${d.day} ${i * 2}:00 · ${s.label}',
                        child: cell(s),
                      ),
                    ),
                ],
              ),
          ], 4),
          Wrap(
            spacing: 12,
            runSpacing: 8,
            children: [
              for (final s in HeatmapSlot.values) legend(cell(s), s.label),
            ],
          ),
        ]),
        panel(context, [
          Text('GPU-hours by day', style: title),
          Wrap(
            spacing: 12,
            children: [
              legend(
                Container(width: 12, height: 12, color: c.contributed),
                'Contributed',
              ),
              legend(
                Container(width: 12, height: 12, color: c.consumed),
                'Consumed',
              ),
            ],
          ),
          SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                for (final d in u.days)
                  SizedBox(
                    width: 40,
                    child: Tooltip(
                      textStyle: mono().copyWith(
                        color: Theme.of(context).colorScheme.onInverseSurface,
                      ),
                      message:
                          '${d.contributed} contributed · ${d.consumed} consumed',
                      child: Column(
                        spacing: 4,
                        children: [
                          Row(
                            mainAxisAlignment: MainAxisAlignment.center,
                            crossAxisAlignment: CrossAxisAlignment.end,
                            spacing: 4,
                            children: [
                              bar(d.contributed, c.contributed),
                              bar(d.consumed, c.consumed),
                            ],
                          ),
                          Text(d.day, style: axis),
                        ],
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ]),
        stack([
          Text('Recent runs', style: title),
          group(context, [
            for (final r in u.runs)
              ListTile(
                title: Text(r.model),
                subtitle: Wrap(
                  spacing: 8,
                  runSpacing: 4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text('${r.when} · ${r.tokens} tokens', style: mono()),
                    tag(
                      context,
                      r.outcome,
                      r.outcome == 'Completed' ? Tone.ok : Tone.amber,
                    ),
                  ],
                ),
              ),
          ]),
        ]),
      ],
    ]);
  }
}
