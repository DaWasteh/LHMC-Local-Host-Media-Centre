import 'dart:async';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:media_kit/media_kit.dart';
import 'package:media_kit_video/media_kit_video.dart';
import '../models/lhmc_models.dart';
import '../services/lhmc_api.dart';
import '../theme/oled_theme.dart';

/// Native Universal Direct Play Player backed by `media_kit` (`libmpv` + `libass`).
/// Plays `.mkv`, 10-bit HEVC, AV1, FLAC, multi-audio, and styled `.ass`/`.ssa` anime subtitles
/// natively across Windows, macOS, Linux, Android, Android TV, and iOS.
class NativePlayerScreen extends StatefulWidget {
  final LhmcApiClient api;
  final String mediaFileId;
  final String title;

  const NativePlayerScreen({
    super.key,
    required this.api,
    required this.mediaFileId,
    required this.title,
  });

  @override
  State<NativePlayerScreen> createState() => _NativePlayerScreenState();
}

class _NativePlayerScreenState extends State<NativePlayerScreen> {
  late final Player _player;
  late final VideoController _controller;
  late final FocusNode _focusNode;
  PlaybackSession? _session;
  Timer? _progressTimer;
  String? _error;

  @override
  void initState() {
    super.initState();
    _player = Player();
    _controller = VideoController(_player);
    _focusNode = FocusNode()..requestFocus();
    _startPlayback();
  }

  Future<void> _startPlayback() async {
    try {
      final session = await widget.api.createNativePlaybackSession(widget.mediaFileId);
      if (!mounted) return;
      setState(() => _session = session);

      final url = widget.api.resolveUrl(session.streamUrl);
      await _player.open(Media(url), play: true);
      if (session.resumePositionMs > 2000) {
        await _player.seek(Duration(milliseconds: session.resumePositionMs));
      }

      _progressTimer = Timer.periodic(const Duration(seconds: 5), (_) {
        _flushProgress();
      });
    } catch (e) {
      if (mounted) setState(() => _error = e.toString());
    }
  }

  Future<void> _flushProgress({bool? completed}) async {
    final s = _session;
    if (s == null) return;
    final pos = _player.state.position.inMilliseconds;
    final dur = _player.state.duration.inMilliseconds;
    try {
      await widget.api.saveProgress(
        contentHash: s.contentHash,
        positionMs: pos,
        durationMs: dur > 0 ? dur : (s.durationMs ?? 0),
        completed: completed,
      );
    } catch (_) {}
  }

  @override
  void dispose() {
    _progressTimer?.cancel();
    _flushProgress();
    _focusNode.dispose();
    _player.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return KeyboardListener(
      focusNode: _focusNode,
      onKeyEvent: (ev) {
        if (ev is! KeyDownEvent) return;
        if (ev.logicalKey == LogicalKeyboardKey.escape) {
          Navigator.of(context).pop();
        } else if (ev.logicalKey == LogicalKeyboardKey.space) {
          _player.playOrPause();
        } else if (ev.logicalKey == LogicalKeyboardKey.arrowRight) {
          _player.seek(_player.state.position + const Duration(seconds: 10));
        } else if (ev.logicalKey == LogicalKeyboardKey.arrowLeft) {
          final target = _player.state.position - const Duration(seconds: 10);
          _player.seek(target.isNegative ? Duration.zero : target);
        }
      },
      child: Scaffold(
        backgroundColor: Colors.black,
        appBar: AppBar(
          backgroundColor: Colors.black.withValues(alpha: 0.78),
          title: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(widget.title, style: const TextStyle(fontSize: 16, fontWeight: FontWeight.w700)),
              if (_session != null)
                Text(
                  '⚡ libmpv Direct Play · ${_session!.reason}',
                  style: const TextStyle(fontSize: 11, color: LhmcTheme.textSecondary),
                ),
            ],
          ),
        ),
        body: _error != null
            ? Center(
                child: Padding(
                  padding: const EdgeInsets.all(24),
                  child: Text('Playback-Fehler: $_error', style: const TextStyle(color: Colors.redAccent)),
                ),
              )
            : Center(
                child: Video(controller: _controller),
              ),
      ),
    );
  }
}
