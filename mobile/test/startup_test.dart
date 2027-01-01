import 'package:flutter_test/flutter_test.dart';
import 'package:popcorn_mobile/main.dart' as app;

void main() {
  testWidgets('headless startup labels the missing-library fallback', (
    tester,
  ) async {
    await tester.runAsync(app.main);
    await tester.pumpAndSettle();
    expect(find.text('Preview Mode'), findsOneWidget);
  });
}
