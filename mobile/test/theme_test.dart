import 'package:flutter_test/flutter_test.dart';
import 'package:popcorn_mobile/theme/popcorn_theme.dart';

void main() {
  for (final dark in [false, true]) {
    test('DESIGN.md palette · dark=$dark', () {
      final theme = popcornTheme(dark);
      final c = theme.extension<PopcornColors>()!;
      final hex = dark
          ? '4DA3FF 12345C 8BC4FF C4DCF8 191C24 0A84FF 2B5088 30D158 FFD60A FF453A 222228 16442A 207A44 30D158 3A3220 6E5824 0A0A0B 0F0F11 161618 28282D F2F2F7 9A9AA2 E9E7E2 232326 161618 242427'
          : '0A62E8 DCE7FB 0A56CC 274775 F5F7FC 0A62E8 8FB6F5 137A3D 9A6300 C7162B EAEAF0 C5E4D0 6AC28C 1B8747 F3E4BE D9B972 F2F2F7 FFFFFF FFFFFF E2E2EA 1C1C1E 5C5C64 F2F0EB E9E9EF F6F6FA FFFFFF';
      expect(
        [
          c.blue,
          c.selected,
          c.onKey,
          c.mutedOnKey,
          c.hero,
          c.contributed,
          c.consumed,
          c.ok,
          c.amber,
          c.danger,
          ...c.heat,
          c.quietBorder,
          c.grouped,
          c.canvas,
          c.surface,
          c.line,
          c.ink,
          c.muted,
          c.tile,
          c.key,
          c.code,
          c.raised,
        ].map((v) => v.toARGB32()),
        hex.split(' ').map((s) => int.parse('ff$s', radix: 16)),
      );
      expect(PopcornColors.tileInk.toARGB32(), 0xff1c1c1e);
      expect(
        theme.filledButtonTheme.style!.backgroundColor!.resolve({})!.toARGB32(),
        0xff0a62e8,
      );
      expect(PopcornColors.stop.toARGB32(), 0xffc7162b);
    });
  }
}
