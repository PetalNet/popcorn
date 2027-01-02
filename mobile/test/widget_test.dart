import 'package:material_ui/material_ui.dart';
import 'package:popcorn_mobile/models/popcorn_models.dart';
import 'package:qr_flutter/qr_flutter.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:popcorn_mobile/main.dart';
import 'package:popcorn_mobile/bridge/popcorn_bridge.dart';
import 'package:popcorn_mobile/theme/popcorn_theme.dart';

class AllowGate implements BiometricGate {
  @override
  Future<bool> confirm(BiometricAction action) async => true;
}

void main() {
  setUpAll(() async {
    TestWidgetsFlutterBinding.ensureInitialized();
    for (final name in ['Public Sans', 'JetBrains Mono']) {
      await (FontLoader(
            name,
          )..addFont(rootBundle.load('assets/${name.replaceAll(' ', '')}.ttf')))
          .load();
    }
  });
  late InMemoryPopcornBridge bridge;
  Future<void> start(WidgetTester t, {double width = 390}) async {
    t.view.devicePixelRatio = 1;
    t.view.physicalSize = Size(width, 844);
    addTearDown(t.view.resetPhysicalSize);
    addTearDown(t.view.resetDevicePixelRatio);
    bridge = InMemoryPopcornBridge(gate: AllowGate());
    await t.pumpWidget(PopcornApp(bridge: bridge));
    await t.pumpAndSettle();
  }

  Future<void> tap(WidgetTester t, String text) async {
    final f = find.text(text).last;
    await t.ensureVisible(f);
    await t.pumpAndSettle();
    await t.tap(f);
    await t.pumpAndSettle();
  }

  testWidgets('compact navigation, heatmap, model search and binding detail', (
    t,
  ) async {
    await start(t, width: 320);
    await tap(t, 'Usage');
    expect(find.text('Confirmed Reciprocity'), findsOneWidget);
    expect(find.text('Activity Heatmap'), findsOneWidget);
    await tap(t, 'Endpoints');
    await t.enterText(find.byType(TextField), 'Desk 1500');
    await t.pumpAndSettle();
    await tap(t, 'Qwen2.5 Coder 32B');
    expect(find.text('/e/w1500/v1'), findsOneWidget);
    expect(find.text('Filtered by policy'), findsOneWidget);
    Navigator.pop(t.element(find.text('/e/w1500/v1')));
    await t.pumpAndSettle();
    await tap(t, 'Models');
    expect(find.text('Model Storage Quota'), findsOneWidget);
    await tap(t, 'Home');
    expect(find.text('Stop Now'), findsOneWidget);
  });
  testWidgets('Settings changes appearance in both directions', (t) async {
    await start(t);
    await t.tap(find.byTooltip('Settings'));
    await t.pumpAndSettle();
    for (final dark in [true, false]) {
      await tap(t, 'Dark mode');
      expect(t.element(find.byType(Scaffold).first).colors.dark, dark);
    }
  });
  testWidgets('one tap releases VRAM and disables Stop Now', (t) async {
    await start(t);
    await tap(t, 'Stop Now');
    expect(bridge.state.nodes.first.target.active, 0);
    expect(find.text('VRAM free'), findsOneWidget);
    expect(
      t
          .widget<FilledButton>(find.widgetWithText(FilledButton, 'Stop Now'))
          .onPressed,
      isNull,
    );
    expect(bridge.state.pending, isEmpty);
  });
  testWidgets('sleeping Node queues Quiet Hours and model acceptance only', (
    t,
  ) async {
    await start(t);
    await tap(t, 'M4 Mini');
    expect(find.text('Offline / Sleeping'), findsOneWidget);
    expect(
      t
          .widget<FilledButton>(find.widgetWithText(FilledButton, 'Stop Now'))
          .onPressed,
      isNull,
    );
    await tap(t, 'Quiet Hours');
    await tap(t, 'Save Quiet Hours');
    expect(bridge.state.pending, hasLength(1));
    await tap(t, 'Models');
    await tap(t, 'Accept & Download');
    expect(bridge.state.pending, hasLength(2));
    await bridge.setOnline('mini', true);
    await t.pumpAndSettle();
    expect(find.text('Applied · Accepted'), findsOneWidget);
    await tap(t, 'Home');
    expect(find.text('Applied'), findsWidgets);
  });
  testWidgets('remote accept, claim override and outgoing request', (t) async {
    await start(t);
    await tap(t, 'Models');
    expect(find.text('Already claimed (2/2)'), findsOneWidget);
    await tap(t, 'Accept & Download');
    expect(find.text('Applied · Accepted'), findsOneWidget);
    await tap(t, 'Install anyway');
    expect(bridge.state.nodes.first.used, 51);
    await tap(t, 'Request Model from Collective');
    await t.enterText(find.byType(TextField).last, 'Sample 7B');
    await t.pumpAndSettle();
    await tap(t, 'Send Model Request');
    expect(bridge.state.requests.last.outgoing, isTrue);
  });

  testWidgets(
    'promotion unlocks Invite Ticket QR and revocation removes access',
    (t) async {
      await start(t);
      Future<void> open(String tooltip) async {
        await t.tap(find.byTooltip(tooltip));
        await t.pumpAndSettle();
      }

      Future<void> close(String text) async {
        Navigator.pop(t.element(find.text(text).last));
        await t.pumpAndSettle();
      }

      await open('Settings');
      await tap(t, 'Promote to Admin Device');
      expect(find.text('Revoke Node Delegation'), findsOneWidget);
      await close('Revoke Node Delegation');
      await open('Pair or invite');
      await tap(t, 'Issue Invite Ticket');
      expect(find.byType(QrImageView), findsOneWidget);
      await close('Issue Invite Ticket');
      await open('Settings');
      await tap(t, 'Revoke Node Delegation');
      expect(find.text('Pair with Admin Device'), findsOneWidget);
    },
  );

  testWidgets('rollups switch while retaining the seven day heatmap', (
    t,
  ) async {
    await start(t);
    await tap(t, 'Usage');
    for (final n in [30, 90, 7]) {
      await tap(t, '${n}d');
      expect(bridge.state.usage.days, hasLength(n));
      expect(find.text('Activity Heatmap'), findsOneWidget);
    }
  });
  testWidgets('settings cannot follow a different Node after refresh', (
    t,
  ) async {
    await start(t);
    await t.tap(find.byTooltip('Settings'));
    await t.pumpAndSettle();
    bridge.state.nodes.removeAt(0);
    await bridge.setOnline('air', true);
    await t.pumpAndSettle();
    expect(find.text('This Node is no longer available.'), findsOneWidget);
    expect(find.text('Save webhook'), findsNothing);
  });
  testWidgets('admin can select Collective and Member for a vote', (t) async {
    await start(t);
    await t.tap(find.byTooltip('Settings'));
    await t.pumpAndSettle();
    await tap(t, 'Promote to Admin Device');
    await tap(t, 'Collective');
    await tap(t, 'Family');
    await tap(t, 'Member');
    await tap(t, 'Sarah');
    await tap(t, 'Vote Roster Removal');
    expect(bridge.state.notices['studio'], contains('Sarah'));
  });
}
