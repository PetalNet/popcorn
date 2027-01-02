import 'package:material_ui/material_ui.dart';
import '../bridge/popcorn_bridge.dart';
import '../models/popcorn_models.dart';
import '../theme/popcorn_theme.dart';
export 'package:material_ui/material_ui.dart';
export '../models/popcorn_models.dart';
export '../theme/popcorn_theme.dart';
export 'glyph.dart';

class Companion extends InheritedWidget {
  const Companion({
    super.key,
    required super.child,
    required this.bridge,
    required this.nodeId,
    required this.select,
    required this.toggle,
  });
  final PopcornRustBridge bridge;
  final String nodeId;
  final ValueChanged<String> select;
  final ValueChanged<bool> toggle;
  CompanionState get data => bridge.state;
  OwnNode get node => data.node(nodeId);
  List<PendingIntent> get pending =>
      data.pending.where((i) => i.command.nodeId == nodeId).toList();
  @override
  bool updateShouldNotify(Companion oldWidget) => true;
  Future<Reply?> run(
    BuildContext context,
    BiometricAction action, {
    String? targetId,
    String value = '',
    bool overrideClaim = false,
    String collective = '',
    int count = 1,
  }) async {
    try {
      final result = await bridge.send(
        Command(
          targetId ?? nodeId,
          action,
          value: value,
          overrideClaim: overrideClaim,
          collective: collective,
          count: count,
        ),
      );
      if (context.mounted) {
        message(
          context,
          result.delivery == Delivery.pending ? 'Pending delivery' : 'Applied',
        );
      }
      return result;
    } catch (e) {
      if (context.mounted) {
        message(context, switch (e) {
          StateError() => e.message,
          FormatException() => e.message,
          _ => 'Could not confirm action. Refresh Node status.',
        });
      }
      return null;
    }
  }
}

extension Scope on BuildContext {
  Companion get app => dependOnInheritedWidgetOfExactType<Companion>()!;
}

void message(BuildContext context, String value) {
  ScaffoldMessenger.of(context)
    ..hideCurrentSnackBar()
    ..showSnackBar(
      SnackBar(content: Text(value), duration: const Duration(seconds: 2)),
    );
}

Widget page(List<Widget> children) => ListView(
  padding: const EdgeInsets.fromLTRB(16, 8, 16, 28),
  children: [
    Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 20,
      children: children,
    ),
  ],
);
Widget stack(List<Widget> children, [double gap = 8]) => Column(
  crossAxisAlignment: CrossAxisAlignment.start,
  spacing: gap,
  children: children,
);
Widget panel(
  BuildContext context,
  List<Widget> children, {
  bool hero = false,
  EdgeInsets? padding,
}) => Container(
  padding:
      padding ??
      (hero
          ? const EdgeInsets.symmetric(horizontal: 24, vertical: 22)
          : const EdgeInsets.all(16)),
  decoration: BoxDecoration(
    color: hero ? context.colors.hero : context.colors.panel,
    borderRadius: BorderRadius.circular(hero ? 20 : 16),
  ),
  child: stack(children, 12),
);
Widget hint(BuildContext context, String text) =>
    Text(text, style: label.copyWith(color: context.colors.muted));

enum Tone { neutral, ok, amber, danger, blue }

Widget tag(BuildContext context, String text, [Tone tone = Tone.neutral]) {
  final c = context.colors;
  final (fg, bg) = switch (tone) {
    Tone.ok => (c.ok, c.okSoft),
    Tone.amber => (c.amber, c.amberSoft),
    Tone.danger => (c.danger, c.dangerSoft),
    Tone.blue => (c.onKey, c.selected),
    _ => (c.muted, c.key),
  };
  return Container(
    padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 3),
    decoration: BoxDecoration(
      color: bg,
      borderRadius: BorderRadius.circular(999),
    ),
    child: Text(
      text,
      style: (RegExp(r"[0-9]").hasMatch(text) ? mono(12) : ui(12)).copyWith(
        color: fg,
      ),
    ),
  );
}

Widget secondary(BuildContext context, String text, VoidCallback? onTap) =>
    FilledButton(
      style: FilledButton.styleFrom(
        backgroundColor: context.colors.key,
        foregroundColor: context.colors.ink,
      ),
      onPressed: onTap,
      child: Text(text),
    );
Widget metrics(BuildContext context, Map<String, String> values) =>
    LayoutBuilder(
      builder: (_, box) => Wrap(
        spacing: 12,
        runSpacing: 12,
        children: [
          for (final e in values.entries)
            SizedBox(
              width: (box.maxWidth - 12) / 2,
              child: stack([
                FittedBox(
                  fit: BoxFit.scaleDown,
                  child: Text(e.value, style: mono(21, 700)),
                ),
                hint(context, e.key),
              ], 0),
            ),
        ],
      ),
    );
Widget track(List<(int, Color)> segments) => ClipRRect(
  borderRadius: BorderRadius.circular(999),
  child: Row(
    children: [
      for (final (size, color) in segments)
        if (size > 0)
          Expanded(
            flex: size,
            child: Container(height: 10, color: color),
          ),
    ],
  ),
);
Widget group(BuildContext context, List<Widget> rows) => Material(
  color: context.colors.panel,
  borderRadius: BorderRadius.circular(16),
  clipBehavior: Clip.antiAlias,
  child: Column(
    children: [
      for (final (i, row) in rows.indexed) ...[
        if (i > 0) const Divider(indent: 16),
        row,
      ],
    ],
  ),
);
