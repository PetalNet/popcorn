import 'dart:async';

import 'bridge/popcorn_bridge.dart';
import 'bridge/native.dart';
import 'screens/common.dart';
import 'screens/home_screen.dart';
import 'screens/models_screen.dart';
import 'screens/endpoints_screen.dart';
import 'screens/usage_screen.dart';
import 'screens/sheets.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  try {
    runApp(PopcornApp(bridge: await startup()));
  } catch (error) {
    final failure = error is StartupFailure
        ? error
        : StartupFailure('startup', describeStartupError(error));
    runApp(StartupErrorApp(failure: failure, retry: startup));
  }
}

class StartupErrorApp extends StatefulWidget {
  const StartupErrorApp({
    super.key,
    required this.failure,
    required this.retry,
  });
  final StartupFailure failure;
  final Future<PopcornRustBridge> Function() retry;

  @override
  State<StartupErrorApp> createState() => _StartupErrorAppState();
}

class _StartupErrorAppState extends State<StartupErrorApp> {
  late StartupFailure _failure = widget.failure;
  PopcornRustBridge? _bridge;
  bool _retrying = false;

  Future<void> _onRetry() async {
    if (_retrying) return;
    setState(() => _retrying = true);
    try {
      final bridge = await widget.retry();
      if (!mounted) return;
      setState(() {
        _bridge = bridge;
        _retrying = false;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _failure = error is StartupFailure
            ? error
            : StartupFailure('startup', describeStartupError(error));
        _retrying = false;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final bridge = _bridge;
    if (bridge != null) {
      return PopcornApp(bridge: bridge);
    }
    return MaterialApp(
      title: 'Popcorn',
      debugShowCheckedModeBanner: false,
      theme: popcornTheme(false),
      darkTheme: popcornTheme(true),
      home: Scaffold(
        body: SafeArea(
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 420),
              child: Padding(
                padding: const EdgeInsets.all(24),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  spacing: 12,
                  children: [
                    const Text(
                      'Popcorn could not start.',
                      textAlign: TextAlign.center,
                      style: TextStyle(
                        fontSize: 18,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    Text(
                      'Phase: ${_failure.phase}\n${_failure.detail}',
                      textAlign: TextAlign.center,
                      style: const TextStyle(
                        fontFamily: 'JetBrains Mono',
                        fontSize: 12,
                      ),
                    ),
                    const SizedBox(height: 4),
                    FilledButton(
                      onPressed: _retrying ? null : _onRetry,
                      child: Text(_retrying ? 'Retrying...' : 'Retry'),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class PopcornApp extends StatefulWidget {
  const PopcornApp({super.key, required this.bridge});
  final PopcornRustBridge bridge;
  @override
  State<PopcornApp> createState() => _PopcornAppState();
}

class _PopcornAppState extends State<PopcornApp> {
  ThemeMode mode = ThemeMode.system;
  String? selected;
  late final Timer timer;
  late final AppLifecycleListener lifecycle;
  bool syncing = false, failed = false;
  Future<void> sync() async {
    if (syncing) return;
    syncing = true;
    try {
      await widget.bridge.refresh();
      if (mounted && failed) setState(() => failed = false);
    } catch (_) {
      if (mounted && !failed) setState(() => failed = true);
    } finally {
      syncing = false;
    }
  }

  @override
  void initState() {
    super.initState();
    Future<void> handoff() async {
      try {
        await widget.bridge.networkChange();
      } catch (_) {
        if (mounted) setState(() => failed = true);
      }
      await sync();
    }

    lifecycle = AppLifecycleListener(onResume: handoff);
    platform.setMethodCallHandler((call) async {
      if (call.method == 'backgroundRefresh') {
        await sync();
        return !failed;
      }
      if (call.method == 'networkChange') await handoff();
      return null;
    });
    timer = Timer.periodic(const Duration(seconds: 5), (_) {
      if (WidgetsBinding.instance.lifecycleState == AppLifecycleState.resumed) {
        sync();
      }
    });
    sync();
  }

  @override
  void dispose() {
    platform.setMethodCallHandler(null);
    timer.cancel();
    lifecycle.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'Popcorn',
    debugShowCheckedModeBanner: false,
    theme: popcornTheme(false),
    darkTheme: popcornTheme(true),
    themeMode: mode,
    builder: (context, child) => ListenableBuilder(
      listenable: widget.bridge,
      builder: (_, _) {
        final nodes = widget.bridge.state.nodes;
        return Companion(
          bridge: widget.bridge,
          nodeId: nodes.any((n) => n.id == selected)
              ? selected!
              : nodes.firstOrNull?.id ?? '',
          select: (id) => setState(() => selected = id),
          toggle: (dark) =>
              setState(() => mode = dark ? ThemeMode.dark : ThemeMode.light),
          child: FocusOutline(child: child!),
        );
      },
    ),
    home: Shell(failed: failed),
  );
}

class Shell extends StatefulWidget {
  const Shell({super.key, required this.failed});
  final bool failed;
  @override
  State<Shell> createState() => _ShellState();
}

class _ShellState extends State<Shell> {
  int index = 0;
  static const names = ['Home', 'Usage', 'Endpoints', 'Models'];
  static const icons = [Glyph.home, Glyph.usage, Glyph.endpoints, Glyph.models];
  @override
  Widget build(BuildContext context) {
    final c = context.colors, a = context.app;
    final paired = a.data.role != null && a.data.nodes.isNotEmpty;
    Widget utility(Glyph icon, String tip, VoidCallback tap) => IconButton(
      tooltip: tip,
      onPressed: tap,
      icon: Container(
        width: 36,
        height: 36,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          color: c.raised,
          border: Border.all(color: c.stroke),
          boxShadow: c.dark
              ? null
              : const [
                  BoxShadow(
                    color: Color(0x1f000000),
                    offset: Offset(0, 6),
                    blurRadius: 20,
                  ),
                  BoxShadow(
                    color: Color(0x0f000000),
                    offset: Offset(0, 1),
                    blurRadius: 3,
                  ),
                ],
        ),
        child: icon.icon(c.ink),
      ),
    );
    return Scaffold(
      appBar: AppBar(
        backgroundColor: c.canvas,
        scrolledUnderElevation: 0,
        centerTitle: false,
        toolbarHeight: 64,
        titleSpacing: 16,
        title: Wrap(
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: 8,
          children: [
            Text(names[index], style: headline),
            if (a.bridge.preview) tag(context, 'Preview Mode'),
          ],
        ),
        actions: [
          utility(Glyph.qr, 'Pair or invite', () => qrSheet(context)),
          if (paired)
            utility(Glyph.settings, 'Settings', () => settingsSheet(context)),
          const SizedBox(width: 8),
        ],
      ),
      body: SafeArea(
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 640),
            child: Column(
              children: [
                if (paired && a.data.nodes.every((n) => !n.online))
                  tag(
                    context,
                    a.data.directPeer
                        ? 'Direct Collective peer'
                        : 'Direct Collective peer unavailable · Cached data',
                    Tone.amber,
                  ),
                if (widget.failed)
                  tag(
                    context,
                    'Refresh failed · Showing cached status',
                    Tone.amber,
                  ),
                Expanded(
                  child: !paired
                      ? Center(
                          child: FilledButton(
                            onPressed: () => qrSheet(context, null, true),
                            child: const Text('Scan pairing code'),
                          ),
                        )
                      : [
                          const HomeScreen(),
                          const UsageScreen(),
                          const EndpointsScreen(),
                          const ModelsScreen(),
                        ][index],
                ),
              ],
            ),
          ),
        ),
      ),
      bottomNavigationBar: Container(
        decoration: BoxDecoration(
          color: c.surface,
          border: Border(top: BorderSide(color: c.line)),
        ),
        child: SafeArea(
          top: false,
          minimum: const EdgeInsets.all(8),
          child: Row(
            spacing: 4,
            children: [
              for (int i = 0; i < 4; i++)
                Expanded(
                  child: Semantics(
                    selected: index == i,
                    button: true,
                    child: Material(
                      color: index == i ? c.selected : c.surface,
                      borderRadius: BorderRadius.circular(12),
                      clipBehavior: Clip.antiAlias,
                      child: InkWell(
                        onTap: () => setState(() => index = i),
                        child: Padding(
                          padding: const EdgeInsets.symmetric(vertical: 8),
                          child: Column(
                            mainAxisSize: MainAxisSize.min,
                            spacing: 4,
                            children: [
                              icons[i].icon(i == index ? c.onKey : c.muted),
                              Text(
                                names[i],
                                style: ui(11.5).copyWith(
                                  color: i == index ? c.onKey : c.muted,
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}
