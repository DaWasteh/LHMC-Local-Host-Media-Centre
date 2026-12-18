import 'package:flutter/material.dart';
import '../models/lhmc_models.dart';
import '../services/lhmc_api.dart';
import '../theme/oled_theme.dart';
import 'player_screen.dart';

class MediaDetailScreen extends StatefulWidget {
  final LhmcApiClient api;
  final String mediaId;

  const MediaDetailScreen({super.key, required this.api, required this.mediaId});

  @override
  State<MediaDetailScreen> createState() => _MediaDetailScreenState();
}

class _MediaDetailScreenState extends State<MediaDetailScreen> {
  MediaItemDetail? _detail;
  int _seasonIdx = 0;
  double _score = 0;
  bool _fav = false;
  bool _master = false;
  final _notesCtrl = TextEditingController();
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() => _loading = true);
    try {
      final d = await widget.api.getMediaDetail(widget.mediaId);
      if (!mounted) return;
      setState(() {
        _detail = d;
        _score = d.item.rating?.score10 ?? 0;
        _fav = d.item.rating?.isFavorite ?? false;
        _master = d.item.rating?.isMasterpiece ?? false;
        _notesCtrl.text = d.item.rating?.notes ?? '';
        _loading = false;
      });
    } catch (_) {
      if (mounted) setState(() => _loading = false);
    }
  }

  void _openPlayer(String fileId, String title) {
    Navigator.of(context)
        .push(
          MaterialPageRoute(
            builder: (_) => NativePlayerScreen(api: widget.api, mediaFileId: fileId, title: title),
          ),
        )
        .then((_) => _load());
  }

  @override
  Widget build(BuildContext context) {
    final d = _detail;
    return Scaffold(
      appBar: AppBar(title: Text(d?.item.title ?? 'Details')),
      body: _loading || d == null
          ? const Center(child: CircularProgressIndicator(color: LhmcTheme.accent))
          : ListView(
              padding: const EdgeInsets.all(20),
              children: [
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    ClipRRect(
                      borderRadius: BorderRadius.circular(10),
                      child: SizedBox(
                        width: 130,
                        height: 195,
                        child: Image.network(
                          widget.api.artworkUrl(d.item.id),
                          fit: BoxFit.cover,
                          errorBuilder: (_, __, ___) => Container(
                            color: LhmcTheme.bgCard,
                            alignment: Alignment.center,
                            child: Text(d.item.kind.toUpperCase()),
                          ),
                        ),
                      ),
                    ),
                    const SizedBox(width: 18),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            d.item.title,
                            style: const TextStyle(fontSize: 24, fontWeight: FontWeight.w800),
                          ),
                          const SizedBox(height: 6),
                          Wrap(
                            spacing: 8,
                            runSpacing: 6,
                            children: [
                              Chip(label: Text(d.item.kind.toUpperCase())),
                              if (d.item.releaseYear != null) Chip(label: Text('${d.item.releaseYear}')),
                              if (d.item.artistOrAuthor != null) Chip(label: Text(d.item.artistOrAuthor!)),
                              ...d.item.genres.map((g) => Chip(label: Text(g))),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 10,
                            runSpacing: 8,
                            children: [
                              if (d.item.kind != 'photo' && d.item.kind != 'book')
                                FilledButton.icon(
                                  onPressed: () {
                                    final fid = d.seasons.isNotEmpty
                                        ? d.seasons[_seasonIdx].episodes.firstOrNull?.files.firstOrNull?.id
                                        : d.files.firstOrNull?.id;
                                    if (fid != null) _openPlayer(fid, d.item.title);
                                  },
                                  icon: const Icon(Icons.play_arrow),
                                  label: const Text('Direct Play (libmpv)'),
                                ),
                              OutlinedButton.icon(
                                onPressed: () async {
                                  final inWl = await widget.api.toggleWatchlist(d.item.id);
                                  if (context.mounted) {
                                    ScaffoldMessenger.of(context).showSnackBar(
                                      SnackBar(
                                        content: Text(
                                          inWl
                                              ? 'Zur Watchlist hinzugefügt'
                                              : 'Von Watchlist entfernt',
                                        ),
                                      ),
                                    );
                                    _load();
                                  }
                                },
                                icon: Icon(d.item.inMyWatchlist ? Icons.bookmark : Icons.bookmark_border),
                                label: Text(d.item.inMyWatchlist ? 'Watchlist ✓' : 'Watchlist'),
                              ),
                              if (const ['movie', 'series', 'anime', 'music', 'book', 'audiobook']
                                  .contains(d.item.kind))
                                OutlinedButton.icon(
                                  onPressed: () async {
                                    final ok = await widget.api.fetchSingleMetadata(
                                      d.item.id,
                                      embedInAudioTags:
                                          d.item.kind == 'music' || d.item.kind == 'audiobook',
                                    );
                                    if (context.mounted) {
                                      ScaffoldMessenger.of(context).showSnackBar(
                                        SnackBar(
                                          content: Text(
                                            ok ? 'Cover aktualisiert' : 'Kein neues Cover gefunden',
                                          ),
                                        ),
                                      );
                                      if (ok) _load();
                                    }
                                  },
                                  icon: const Icon(Icons.image_search),
                                  label: const Text('Cover laden'),
                                ),
                            ],
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 24),
                if (d.seasons.isNotEmpty) ...[
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: [
                      const Text('Episoden', style: TextStyle(fontSize: 18, fontWeight: FontWeight.w700)),
                      DropdownButton<int>(
                        value: _seasonIdx,
                        dropdownColor: const Color(0xFF141824),
                        items: [
                          for (var i = 0; i < d.seasons.length; i++)
                            DropdownMenuItem(
                              value: i,
                              child: Text(d.seasons[i].title ?? 'Staffel ${d.seasons[i].seasonNumber}'),
                            ),
                        ],
                        onChanged: (v) => setState(() => _seasonIdx = v ?? 0),
                      ),
                    ],
                  ),
                  const SizedBox(height: 8),
                  ...d.seasons[_seasonIdx].episodes.map((ep) {
                    final f = ep.files.firstOrNull;
                    return Card(
                      child: ListTile(
                        title: Text(
                          'S${ep.seasonNumber.toString().padLeft(2, '0')}E${ep.episodeNumber.toString().padLeft(2, '0')}${ep.title != null ? ' · ${ep.title}' : ''}',
                        ),
                        subtitle: Text(f?.fileName ?? 'Offline'),
                        trailing: f != null
                            ? IconButton(
                                icon: const Icon(Icons.play_circle_fill, color: LhmcTheme.accent, size: 32),
                                onPressed: () => _openPlayer(f.id, '${d.item.title} E${ep.episodeNumber}'),
                              )
                            : null,
                      ),
                    );
                  }),
                ] else if (d.item.kind == 'photo') ...[
                  Text(
                    'Fotos & Kamera-RAW (${d.files.length} Aufnahmen · RAW+JPEG dedupliziert)',
                    style: const TextStyle(fontSize: 18, fontWeight: FontWeight.w700),
                  ),
                  const SizedBox(height: 12),
                  GridView.builder(
                    shrinkWrap: true,
                    physics: const NeverScrollableScrollPhysics(),
                    itemCount: d.files.length,
                    gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
                      maxCrossAxisExtent: 200,
                      childAspectRatio: 3 / 2,
                      crossAxisSpacing: 10,
                      mainAxisSpacing: 10,
                    ),
                    itemBuilder: (_, idx) {
                      final f = d.files[idx];
                      return ClipRRect(
                        borderRadius: BorderRadius.circular(8),
                        child: Stack(
                          fit: StackFit.expand,
                          children: [
                            Image.network(widget.api.previewUrl(f.id), fit: BoxFit.cover),
                            Positioned(
                              right: 6,
                              bottom: 6,
                              child: Container(
                                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
                                color: Colors.black87,
                                child: Text(
                                  f.companionPreviewPath != null
                                      ? '${f.extension.toUpperCase()}+JPG'
                                      : f.extension.toUpperCase(),
                                  style: const TextStyle(fontSize: 10, fontWeight: FontWeight.w700),
                                ),
                              ),
                            ),
                          ],
                        ),
                      );
                    },
                  ),
                ],
                const SizedBox(height: 24),
                Card(
                  child: Padding(
                    padding: const EdgeInsets.all(16),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        const Text('Eigene Bewertung (1–10 in 0,5er-Schritten)',
                            style: TextStyle(fontSize: 16, fontWeight: FontWeight.w700)),
                        const SizedBox(height: 8),
                        Row(
                          children: [
                            Text(
                              _score >= 1 ? '★ ${_score.toStringAsFixed(1)}' : '— / 10',
                              style: const TextStyle(
                                  fontSize: 20, fontWeight: FontWeight.w800, color: LhmcTheme.gold),
                            ),
                            Expanded(
                              child: Slider(
                                value: _score,
                                min: 0,
                                max: 10,
                                divisions: 20,
                                activeColor: LhmcTheme.gold,
                                onChanged: (v) => setState(() => _score = v),
                              ),
                            ),
                          ],
                        ),
                        Wrap(
                          spacing: 10,
                          children: [
                            FilterChip(
                              label: const Text('♥ Favorit'),
                              selected: _fav,
                              onSelected: (v) => setState(() => _fav = v),
                            ),
                            FilterChip(
                              label: const Text('👑 Meisterwerk'),
                              selected: _master,
                              onSelected: (v) => setState(() => _master = v),
                            ),
                          ],
                        ),
                        const SizedBox(height: 10),
                        TextField(
                          controller: _notesCtrl,
                          decoration: const InputDecoration(hintText: 'Eigene Kurznotiz...'),
                        ),
                        const SizedBox(height: 12),
                        FilledButton(
                          onPressed: () async {
                            await widget.api.saveRating(
                              mediaId: d.item.id,
                              score10: _score >= 1 ? _score : null,
                              isFavorite: _fav,
                              isMasterpiece: _master,
                              notes: _notesCtrl.text.trim().isEmpty ? null : _notesCtrl.text.trim(),
                            );
                            if (context.mounted) {
                              ScaffoldMessenger.of(context).showSnackBar(
                                const SnackBar(content: Text('Bewertung gespeichert')),
                              );
                            }
                          },
                          child: const Text('Bewertung speichern'),
                        ),
                      ],
                    ),
                  ),
                ),
              ],
            ),
    );
  }
}
