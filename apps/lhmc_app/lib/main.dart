import 'package:flutter/material.dart';
import 'package:media_kit/media_kit.dart';
import 'screens/home_screen.dart';
import 'services/lhmc_api.dart';
import 'theme/oled_theme.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  MediaKit.ensureInitialized();

  final api = LhmcApiClient();
  await api.init();

  runApp(LhmcApp(api: api));
}

class LhmcApp extends StatelessWidget {
  final LhmcApiClient api;

  const LhmcApp({super.key, required this.api});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'LHMC – Local Host Media Centre',
      debugShowCheckedModeBanner: false,
      theme: LhmcTheme.darkOled(),
      home: HomeScreen(api: api),
    );
  }
}
