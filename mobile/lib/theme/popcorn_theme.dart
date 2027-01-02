import 'package:material_ui/material_ui.dart';

class PopcornColors extends ThemeExtension<PopcornColors> {
  const PopcornColors(this.dark);
  final bool dark;
  Color pair(int a, int b) => Color(0xff000000 | (dark ? b : a));
  Color get blue => pair(0x0A62E8, 0x4DA3FF);
  static const fill = Color(0xff0A62E8),
      stop = Color(0xffC7162B),
      tileInk = Color(0xff1C1C1E);
  Color get selected => pair(0xDCE7FB, 0x12345C);
  Color get onKey => pair(0x0A56CC, 0x8BC4FF);
  Color get mutedOnKey => pair(0x274775, 0xC4DCF8);
  Color get hero => pair(0xF5F7FC, 0x191C24);
  Color get contributed => pair(0x0A62E8, 0x0A84FF);
  Color get consumed => pair(0x8FB6F5, 0x2B5088);
  Color get ok => pair(0x137A3D, 0x30D158);
  Color get amber => pair(0x9A6300, 0xFFD60A);
  Color get danger => pair(0xC7162B, 0xFF453A);
  Color get okSoft =>
      dark ? ok.withValues(alpha: .16) : const Color(0xffE5F4EB);
  Color get amberSoft =>
      dark ? amber.withValues(alpha: .16) : const Color(0xffFCF2DB);
  Color get dangerSoft =>
      dark ? danger.withValues(alpha: .16) : const Color(0xffFCE8EB);
  Color get quietBorder => pair(0xD9B972, 0x6E5824);
  List<Color> get heat => [
    pair(0xEAEAF0, 0x222228),
    pair(0xC5E4D0, 0x16442A),
    pair(0x6AC28C, 0x207A44),
    pair(0x1B8747, 0x30D158),
    pair(0xF3E4BE, 0x3A3220),
  ];
  Color get grouped => pair(0xF2F2F7, 0x0A0A0B);
  Color get canvas => pair(0xffffff, 0x0F0F11);
  Color get surface => pair(0xffffff, 0x161618);
  Color get panel => dark ? surface : grouped;
  Color get raised => pair(0xffffff, 0x242427);
  Color get stroke => dark ? const Color(0xff323236) : Colors.transparent;
  Color get code => pair(0xF6F6FA, 0x161618);
  Color get key => pair(0xE9E9EF, 0x232326);
  Color get line => pair(0xE2E2EA, 0x28282D);
  Color get ink => pair(0x1C1C1E, 0xF2F2F7);
  Color get muted => pair(0x5C5C64, 0x9A9AA2);
  Color get tile => pair(0xF2F0EB, 0xE9E7E2);
  @override
  PopcornColors copyWith({bool? dark}) => PopcornColors(dark ?? this.dark);
  @override
  PopcornColors lerp(PopcornColors? other, double t) =>
      t < .5 ? this : other ?? this;
}

extension Palette on BuildContext {
  PopcornColors get colors => Theme.of(this).extension<PopcornColors>()!;
}

TextStyle ui(double size, [int weight = 600, double tracking = 0]) => TextStyle(
  fontFamily: 'Public Sans',
  fontSize: size,
  height: 1.45,
  fontWeight: FontWeight.values[weight ~/ 100 - 1],
  fontVariations: [FontVariation('wght', weight.toDouble())],
  letterSpacing: tracking,
);
final headline = ui(22, 700, -.44),
    large = ui(19, 700, -.285),
    title = ui(16, 700, -.16),
    strong = ui(14.5),
    control = ui(13.5),
    label = ui(12.5);
TextStyle mono([double size = 12.5, int weight = 400]) =>
    ui(size, weight, size == 21 ? -.42 : 0).copyWith(
      fontFamily: 'JetBrains Mono',
      fontFamilyFallback: ['Menlo', 'monospace'],
      fontFeatures: [const FontFeature.tabularFigures()],
      height: size == 12.5 ? 1.55 : 1.45,
    );
ThemeData popcornTheme(bool dark) {
  final c = PopcornColors(dark);
  final scheme = (dark ? const ColorScheme.dark() : const ColorScheme.light())
      .copyWith(
        primary: c.blue,
        onPrimary: dark ? Colors.black : Colors.white,
        secondary: c.blue,
        surface: c.surface,
        onSurface: c.ink,
        onSurfaceVariant: c.muted,
        outline: c.line,
        outlineVariant: c.line,
        error: c.danger,
        primaryContainer: c.selected,
        onPrimaryContainer: c.onKey,
        surfaceTint: Colors.transparent,
      );
  final border = OutlineInputBorder(
    borderRadius: BorderRadius.circular(12),
    borderSide: BorderSide(color: c.line),
  );
  final button = FilledButton.styleFrom(
    backgroundColor: PopcornColors.fill,
    foregroundColor: Colors.white,
    minimumSize: const Size(0, 38),
    padding: const EdgeInsets.symmetric(horizontal: 15, vertical: 7),
    textStyle: control,
    animationDuration: const Duration(milliseconds: 150),
  );
  return ThemeData(
    useMaterial3: true,
    colorScheme: scheme,
    extensions: [c],
    fontFamily: 'Public Sans',
    scaffoldBackgroundColor: c.canvas,
    textTheme: TextTheme(
      bodyMedium: ui(15, 400),
      bodyLarge: ui(15, 400),
      titleMedium: strong,
      labelLarge: control,
    ),
    dividerTheme: DividerThemeData(color: c.line, space: 1, thickness: 1),
    filledButtonTheme: FilledButtonThemeData(style: button),
    textButtonTheme: TextButtonThemeData(
      style: TextButton.styleFrom(textStyle: control),
    ),
    inputDecorationTheme: InputDecorationTheme(
      filled: true,
      fillColor: c.surface,
      enabledBorder: border,
      border: border,
      focusedBorder: border.copyWith(
        borderSide: BorderSide(width: 2, color: c.blue),
      ),
      contentPadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
    ),
    bottomSheetTheme: BottomSheetThemeData(
      backgroundColor: c.grouped,
      modalBarrierColor: Colors.black.withValues(alpha: .36),
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(
          top: Radius.circular(24),
          bottom: Radius.circular(18),
        ),
      ),
    ),
  );
}

/// Paint above clips so navigation and horizontally scrolling devices share
/// the same keyboard outline as buttons.
class FocusOutline extends StatefulWidget {
  const FocusOutline({super.key, required this.child});
  final Widget child;
  @override
  State<FocusOutline> createState() => _FocusOutlineState();
}

class _FocusOutlineState extends State<FocusOutline> {
  final manager = FocusManager.instance;
  final revision = ValueNotifier(0);
  void changed() => revision.value++;
  void mode(FocusHighlightMode _) => changed();
  @override
  void initState() {
    super.initState();
    manager.addListener(changed);
    manager.addHighlightModeListener(mode);
  }

  @override
  void dispose() {
    manager.removeListener(changed);
    manager.removeHighlightModeListener(mode);
    revision.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) =>
      NotificationListener<ScrollNotification>(
        onNotification: (_) {
          changed();
          return false;
        },
        child: CustomPaint(
          foregroundPainter: _Outline(revision, context, context.colors.blue),
          child: widget.child,
        ),
      );
}

class _Outline extends CustomPainter {
  _Outline(Listenable changes, this.context, this.color)
    : super(repaint: changes);
  final BuildContext context;
  final Color color;
  @override
  void paint(Canvas canvas, Size size) {
    final manager = FocusManager.instance;
    if (manager.highlightMode != FocusHighlightMode.traditional ||
        !context.mounted) {
      return;
    }
    final focus = manager.primaryFocus;
    if (focus == null || focus is FocusScopeNode) return;
    final box = focus.context?.findRenderObject();
    final host = context.findRenderObject();
    if (box is! RenderBox ||
        !box.attached ||
        !box.hasSize ||
        host is! RenderBox) {
      return;
    }
    final rect = (host.globalToLocal(box.localToGlobal(Offset.zero)) & box.size)
        .inflate(3);
    canvas.drawRRect(
      RRect.fromRectAndRadius(rect, const Radius.circular(14)),
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2
        ..color = color,
    );
  }

  @override
  bool shouldRepaint(_Outline old) => true;
}
