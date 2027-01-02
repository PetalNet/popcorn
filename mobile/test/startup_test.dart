import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:popcorn_mobile/bridge/native.dart';
import 'package:popcorn_mobile/bridge/popcorn_bridge.dart';
import 'package:popcorn_mobile/main.dart' as app;

void main() {
  testWidgets('headless startup labels the missing-library fallback', (
    tester,
  ) async {
    await tester.runAsync(app.main);
    await tester.pumpAndSettle();
    expect(find.text('Preview Mode'), findsOneWidget);
  });

  testWidgets('startup error screen shows safe phase diagnostic and retries', (
    tester,
  ) async {
    var attempts = 0;
    await tester.pumpWidget(
      app.StartupErrorApp(
        failure: const StartupFailure(
          'hardware keystore',
          'KEYSTORE: StrongBoxUnavailableException',
        ),
        retry: () async {
          attempts++;
          return InMemoryPopcornBridge();
        },
      ),
    );
    expect(find.text('Popcorn could not start.'), findsOneWidget);
    expect(find.textContaining('Phase: hardware keystore'), findsOneWidget);
    expect(
      find.textContaining('StrongBoxUnavailableException'),
      findsOneWidget,
    );

    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(attempts, 1);
    expect(find.text('Preview Mode'), findsOneWidget);
  });

  test('describeStartupError sanitizes paths and long hex strings', () {
    final msg = describeStartupError(
      PlatformException(
        code: 'KEYSTORE',
        message: 'Failed at /data/user/0/app/secret with deadbeefdeadbeefdeadbeefdeadbeef',
      ),
    );
    expect(msg, contains('KEYSTORE:'));
    expect(msg, isNot(contains('/data/user')));
    expect(msg, isNot(contains('deadbeef')));
    expect(msg, contains('<path>'));
    expect(msg, contains('<redacted>'));
  });

  test('zeroizeBytes clears mutable buffers and tolerates unmodifiable views', () {
    final mutable = Uint8List.fromList([1, 2, 3, 4]);
    zeroizeBytes(mutable);
    expect(mutable, everyElement(0));

    final readonly = Uint8List.fromList([5, 6, 7, 8]).asUnmodifiableView();
    expect(() => zeroizeBytes(readonly), returnsNormally);
  });
}
