import 'package:flutter/material.dart';

class LhmcTheme {
  static const Color bgOled = Color(0xFF050507);
  static const Color bgSurface = Color(0xFF0E1016);
  static const Color bgCard = Color(0xFF131620);
  static const Color accent = Color(0xFFE50914);
  static const Color gold = Color(0xFFF5B82E);
  static const Color textPrimary = Color(0xFFF5F6FA);
  static const Color textSecondary = Color(0xFFA5ADBE);

  static ThemeData darkOled() {
    return ThemeData(
      useMaterial3: true,
      brightness: Brightness.dark,
      scaffoldBackgroundColor: bgOled,
      canvasColor: bgSurface,
      colorScheme: const ColorScheme.dark(
        primary: accent,
        secondary: gold,
        surface: bgSurface,
        onPrimary: Colors.white,
        onSurface: textPrimary,
      ),
      cardTheme: CardThemeData(
        color: bgCard,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(10),
          side: BorderSide(color: Colors.white.withValues(alpha: 0.08)),
        ),
      ),
      appBarTheme: const AppBarTheme(
        backgroundColor: Color(0xEE050507),
        elevation: 0,
        foregroundColor: textPrimary,
      ),
      inputDecorationTheme: InputDecorationTheme(
        filled: true,
        fillColor: const Color(0xFF141824),
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(8),
          borderSide: BorderSide(color: Colors.white.withValues(alpha: 0.16)),
        ),
      ),
    );
  }
}
