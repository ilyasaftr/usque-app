import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:transque/core/transque_theme.dart';
import 'package:transque/widgets/transque_logo.dart';

void main() {
  testWidgets('logo follows explicit and system themes without changing size', (
    tester,
  ) async {
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.light;
    addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);

    Future<void> host(ThemeMode mode) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: TransqueTheme.light(),
          darkTheme: TransqueTheme.dark(),
          themeMode: mode,
          home: const Scaffold(body: TransqueLogo(size: 17)),
        ),
      );
      await tester.pumpAndSettle();
    }

    void expectAsset(String asset) {
      final image = tester.widget<Image>(find.byType(Image));
      expect((image.image as AssetImage).assetName, asset);
      expect(tester.getSize(find.byType(Image)), const Size(17, 17));
      expect(image.excludeFromSemantics, isTrue);
    }

    await host(ThemeMode.light);
    expectAsset(TransqueLogo.lightAsset);
    await host(ThemeMode.dark);
    expectAsset(TransqueLogo.darkAsset);
    await host(ThemeMode.system);
    expectAsset(TransqueLogo.lightAsset);
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
    await tester.pumpAndSettle();
    expectAsset(TransqueLogo.darkAsset);
  });

  testWidgets('standalone logo supplies exactly one accessible label', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    try {
      await tester.pumpWidget(
        MaterialApp(
          theme: TransqueTheme.light(),
          home: const TransqueLogo(size: 40, semanticLabel: 'Transque'),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.bySemanticsLabel('Transque'), findsOneWidget);
    } finally {
      semantics.dispose();
    }
  });
}
