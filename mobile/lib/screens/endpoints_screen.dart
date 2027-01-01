import 'package:flutter/services.dart';
import 'common.dart';

class EndpointsScreen extends StatefulWidget {
  const EndpointsScreen({super.key});
  @override
  State<EndpointsScreen> createState() => _EndpointsScreenState();
}

class _EndpointsScreenState extends State<EndpointsScreen> {
  String query = '';
  @override
  Widget build(BuildContext context) {
    final c = context.colors, all = context.app.data.endpoints;
    final matches = <String, List<EndpointSummary>>{};
    for (final e in all) {
      if ('${e.model} ${e.canary} ${e.node} ${e.collective} ${e.target} ${e.path}'
          .toLowerCase()
          .contains(query)) {
        (matches[e.model] ??= []).add(e);
      }
    }
    final groups = matches.entries.toList();
    final border = OutlineInputBorder(
      borderRadius: BorderRadius.circular(999),
      borderSide: BorderSide(color: c.line),
    );
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 16),
          child: stack([
            TextField(
              onChanged: (v) => setState(() => query = v.trim().toLowerCase()),
              decoration: InputDecoration(
                hintText: 'Search models or canaries',
                prefixIcon: Center(
                  widthFactor: 1,
                  child: Glyph.search.icon(c.muted, 18),
                ),
                fillColor: c.panel,
                enabledBorder: border,
                focusedBorder: border.copyWith(
                  borderSide: BorderSide(width: 2, color: c.blue),
                ),
              ),
            ),
            hint(
              context,
              '${matches.length} models · ${all.map((e) => e.node).toSet().length} Nodes in index',
            ),
            const Text('Choose a model to see its 1:1 Endpoint Bindings.'),
          ], 12),
        ),
        if (groups.isEmpty) const Text('No matching models'),
        Expanded(
          child: ListView.separated(
            padding: const EdgeInsets.symmetric(horizontal: 16),
            itemCount: groups.length,
            separatorBuilder: (_, _) => const SizedBox(height: 8),
            itemBuilder: (_, i) {
              final g = groups[i];
              return group(context, [
                ListTile(
                  title: Text(g.key),
                  subtitle: Text('${g.value.length} bindings', style: mono()),
                  trailing: Glyph.next.icon(c.muted),
                  onTap: () => showModalBottomSheet<void>(
                    context: context,
                    isScrollControlled: true,
                    useSafeArea: true,
                    builder: (context) => FractionallySizedBox(
                      heightFactor: .82,
                      child: Column(
                        children: [
                          const SizedBox(height: 16),
                          Text(g.key, style: large),
                          hint(
                            context,
                            'Endpoint Bindings · Tap a path to copy',
                          ),
                          Expanded(
                            child: ListView.builder(
                              padding: const EdgeInsets.all(16),
                              itemCount: g.value.length,
                              itemBuilder: (_, j) {
                                final e = g.value[j];
                                return Padding(
                                  padding: const EdgeInsets.only(bottom: 12),
                                  child: panel(context, [
                                    Text(
                                      '${e.node} · ${e.target}',
                                      style: strong,
                                    ),
                                    hint(
                                      context,
                                      '${e.collective} · ${e.revision}',
                                    ),
                                    Wrap(
                                      spacing: 8,
                                      runSpacing: 4,
                                      children: [
                                        tag(
                                          context,
                                          'Capability Canary · ${e.canary}',
                                          Tone.ok,
                                        ),
                                        if (e.filtered)
                                          tag(
                                            context,
                                            'Filtered by policy',
                                            Tone.amber,
                                          ),
                                      ],
                                    ),
                                    TextButton(
                                      onPressed: () async {
                                        await Clipboard.setData(
                                          ClipboardData(text: e.path),
                                        );
                                        if (context.mounted) {
                                          message(
                                            context,
                                            'Copied Endpoint Binding',
                                          );
                                        }
                                      },
                                      style: TextButton.styleFrom(
                                        backgroundColor: c.code,
                                        shape: RoundedRectangleBorder(
                                          borderRadius: BorderRadius.circular(
                                            10,
                                          ),
                                        ),
                                      ),
                                      child: Text(e.path, style: mono()),
                                    ),
                                  ]),
                                );
                              },
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ]);
            },
          ),
        ),
      ],
    );
  }
}
