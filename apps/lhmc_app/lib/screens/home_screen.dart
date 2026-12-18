import 'package:flutter/material.dart';
import '../models/lhmc_models.dart';
import '../services/lhmc_api.dart';
import '../theme/oled_theme.dart';
import '../widgets/media_card.dart';
import 'detail_screen.dart';

class HomeScreen extends StatefulWidget {
  final LhmcApiClient api;

  const HomeScreen({super.key, required this.api});

  @override
  State<HomeScreen> createState() => _HomeScreenState();
}

class _HomeScreenState extends State<HomeScreen> {
  HomeShelves? _home;
  List<ProfileRecord> _profiles = [];
  List<MediaItemSummary> _gridItems = [];
  String _selectedTab = 'home';
  bool _loading = true;
  String? _error;

  static const _tabs = [
    ('home', 'Start'),
    ('movie', 'Filme'),
    ('series', 'Serien'),
    ('anime', 'Anime'),
    ('music', 'Musik'),
    ('music_video', 'Musikvideos'),
    ('book', 'Bücher'),
    ('audiobook', 'Hörbücher'),
    ('photo', 'Fotos'),
    ('home_video', 'Videos'),
    ('audio', 'Audio'),
  ];

  @override
  void initState() {
    super.initState();
    _refresh();
  }

  Future<void> _refresh() async {
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final profs = await widget.api.listProfiles().catchError((_) => <ProfileRecord>[]);
      if (mounted) _profiles = profs;
      if (_selectedTab == 'home') {
        final h = await widget.api.getHome();
        if (mounted) setState(() => _home = h);
      } else {
        final items = await widget.api.queryMedia(kind: _selectedTab);
        if (mounted) setState(() => _gridItems = items);
      }
    } catch (e) {
      if (mounted) setState(() => _error = e.toString());
    } finally {
      if (mounted) setState(() => _loading = false);
    }
  }

  void _openDetail(String mediaId) {
    Navigator.of(context)
        .push(MaterialPageRoute(builder: (_) => MediaDetailScreen(api: widget.api, mediaId: mediaId)))
        .then((_) => _refresh());
  }

  Future<void> _showProfileDialog() async {
    if (_profiles.isEmpty) {
      _profiles = await widget.api.listProfiles().catchError((_) => <ProfileRecord>[]);
    }
    if (!mounted) return;
    final picked = await showDialog<String>(
      context: context,
      builder: (ctx) => AlertDialog(
        backgroundColor: LhmcTheme.bgCard,
        title: const Text('Profil wechseln'),
        content: SizedBox(
          width: 320,
          child: ListView(
            shrinkWrap: true,
            children: _profiles
                .map(
                  (p) => ListTile(
                    leading: Text(p.avatarKey, style: const TextStyle(fontSize: 22)),
                    title: Text(p.name),
                    subtitle: Text(p.isGroup
                        ? 'Gemeinsamer Duo-Account'
                        : p.isKids
                            ? 'Kinder-Konto'
                            : 'Einzelprofil'),
                    selected: p.id == widget.api.profileId,
                    onTap: () => Navigator.pop(ctx, p.id),
                  ),
                )
                .toList(),
          ),
        ),
      ),
    );
    if (picked != null && picked != widget.api.profileId) {
      final currentProf = _profiles.where((p) => p.id == widget.api.profileId).firstOrNull;
      final targetProf = _profiles.where((p) => p.id == picked).firstOrNull;
      if (currentProf != null && currentProf.isKids && targetProf != null && !targetProf.isKids) {
        final pinReq = await widget.api.isParentalPinRequired().catchError((_) => false);
        if (pinReq && mounted) {
          final ok = await _promptParentalPin(targetProf.name);
          if (!ok) return;
        }
      }
      await widget.api.setProfileId(picked);
      await _refresh();
    }
  }

  Future<bool> _promptParentalPin(String targetName) async {
    final ctrl = TextEditingController();
    String? errMsg;
    final verified = await showDialog<bool>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setLocal) => AlertDialog(
          backgroundColor: LhmcTheme.bgCard,
          title: const Text('🔐 Eltern-PIN erforderlich'),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text('Zum Wechseln zu „$targetName“ bitte Eltern-PIN eingeben.'),
              const SizedBox(height: 12),
              TextField(
                controller: ctrl,
                obscureText: true,
                keyboardType: TextInputType.number,
                decoration: InputDecoration(
                  labelText: 'Eltern-PIN',
                  errorText: errMsg,
                ),
              ),
            ],
          ),
          actions: [
            TextButton(onPressed: () => Navigator.pop(ctx, false), child: const Text('Abbrechen')),
            FilledButton(
              onPressed: () async {
                try {
                  final ok = await widget.api.verifyParentalPin(ctrl.text.trim());
                  if (ok && ctx.mounted) {
                    Navigator.pop(ctx, true);
                  } else {
                    setLocal(() => errMsg = 'Falsche Eltern-PIN');
                  }
                } catch (e) {
                  setLocal(() => errMsg = e.toString());
                }
              },
              child: const Text('Bestätigen'),
            ),
          ],
        ),
      ),
    );
    ctrl.dispose();
    return verified == true;
  }

  Future<void> _showServerDialog() async {
    final ctrl = TextEditingController(text: widget.api.baseUrl);
    final saved = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        backgroundColor: LhmcTheme.bgCard,
        title: const Text('LHMC Media-Core Server'),
        content: TextField(
          controller: ctrl,
          decoration: const InputDecoration(
            labelText: 'Server-Adresse (z. B. http://192.168.1.100:8484)',
          ),
        ),
        actions: [
          TextButton(onPressed: () => Navigator.pop(ctx, false), child: const Text('Abbrechen')),
          FilledButton(onPressed: () => Navigator.pop(ctx, true), child: const Text('Verbinden')),
        ],
      ),
    );
    if (saved == true) {
      await widget.api.setServerUrl(ctrl.text);
      await _refresh();
    }
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: Row(
          children: [
            Image.asset('assets/logo-mark.png', height: 28, width: 28),
            const SizedBox(width: 8),
            const Text(
              'LHMC',
              style: TextStyle(
                color: Colors.white,
                fontWeight: FontWeight.w900,
                letterSpacing: 1.8,
              ),
            ),
            const SizedBox(width: 16),
            Expanded(
              child: SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                child: Row(
                  children: _tabs.map((t) {
                    final active = _selectedTab == t.$1;
                    return Padding(
                      padding: const EdgeInsets.only(right: 6),
                      child: ChoiceChip(
                        label: Text(t.$2),
                        selected: active,
                        selectedColor: LhmcTheme.accent,
                        onSelected: (_) {
                          setState(() => _selectedTab = t.$1);
                          _refresh();
                        },
                      ),
                    );
                  }).toList(),
                ),
              ),
            ),
          ],
        ),
        actions: [
          TextButton(
            onPressed: _showProfileDialog,
            child: Text(
              '${_home?.activeProfile?.avatarKey ?? '🎬'} ${_home?.activeProfile?.name ?? widget.api.profileId}',
              style: const TextStyle(color: Colors.white, fontWeight: FontWeight.w700),
            ),
          ),
          IconButton(
            icon: const Icon(Icons.dns_outlined),
            tooltip: 'Server-Adresse konfigurieren',
            onPressed: _showServerDialog,
          ),
          IconButton(
            icon: const Icon(Icons.refresh),
            tooltip: 'Aktualisieren',
            onPressed: _refresh,
          ),
        ],
      ),
      body: _loading
          ? const Center(child: CircularProgressIndicator(color: LhmcTheme.accent))
          : _error != null
              ? Center(
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text('Server nicht erreichbar (${widget.api.baseUrl})',
                          style: const TextStyle(fontSize: 16, fontWeight: FontWeight.w700)),
                      const SizedBox(height: 8),
                      Text(_error!, style: const TextStyle(color: LhmcTheme.textSecondary)),
                      const SizedBox(height: 16),
                      FilledButton(onPressed: _showServerDialog, child: const Text('Server-IP ändern')),
                    ],
                  ),
                )
              : _selectedTab == 'home'
                  ? _buildHomeShelves(_home!)
                  : _buildCategoryGrid(),
    );
  }

  Widget _buildHomeShelves(HomeShelves home) {
    return ListView(
      padding: const EdgeInsets.symmetric(vertical: 16),
      children: [
        if (home.continueWatching.isNotEmpty)
          _buildCarousel(
            'Weiterschauen',
            home.continueWatching
                .map(
                  (cw) => FocusableMediaCard(
                    item: cw.media,
                    api: widget.api,
                    width: 240,
                    aspectRatio: 16 / 10,
                    progressRatio: cw.progress.ratio,
                    onTap: () => _openDetail(cw.media.id),
                  ),
                )
                .toList(),
            height: 225,
          ),
        if (home.myWatchlist.isNotEmpty)
          _buildSummaryCarousel('★ Meine Watchlist', home.myWatchlist),
        for (final lw in home.linkedWatchlists)
          if (lw.items.isNotEmpty)
            _buildSummaryCarousel('👥 Watchlist: ${lw.profileName}', lw.items),
        if (home.topRated.isNotEmpty) _buildSummaryCarousel('Deine Top-Bewertungen', home.topRated),
        if (home.recentlyAdded.isNotEmpty) _buildSummaryCarousel('Zuletzt hinzugefügt', home.recentlyAdded),
        if (home.movies.isNotEmpty) _buildSummaryCarousel('Filme', home.movies),
        if (home.series.isNotEmpty) _buildSummaryCarousel('Serien', home.series),
        if (home.anime.isNotEmpty) _buildSummaryCarousel('Anime', home.anime),
        if (home.photos.isNotEmpty)
          _buildSummaryCarousel('Fotos & RAW-Alben', home.photos, aspect: 16 / 10, width: 220, height: 210),
        if (home.homeVideos.isNotEmpty)
          _buildSummaryCarousel('Videos · Kamera-Aufnahmen', home.homeVideos, aspect: 16 / 10, width: 220, height: 210),
        if (home.audioRecordings.isNotEmpty)
          _buildSummaryCarousel('Audio · Aufnahmen', home.audioRecordings, aspect: 1, height: 240),
        if (home.music.isNotEmpty) _buildSummaryCarousel('Musik', home.music, aspect: 1, height: 240),
        if (home.books.isNotEmpty) _buildSummaryCarousel('Bücher (.epub)', home.books),
        if (home.audiobooks.isNotEmpty) _buildSummaryCarousel('Hörbücher', home.audiobooks, aspect: 1, height: 240),
      ],
    );
  }

  Widget _buildSummaryCarousel(
    String title,
    List<MediaItemSummary> items, {
    double width = 165,
    double aspect = 2 / 3,
    double height = 315,
  }) {
    return _buildCarousel(
      title,
      items
          .map(
            (m) => FocusableMediaCard(
              item: m,
              api: widget.api,
              width: width,
              aspectRatio: aspect,
              onTap: () => _openDetail(m.id),
            ),
          )
          .toList(),
      height: height,
    );
  }

  Widget _buildCarousel(String title, List<Widget> cards, {required double height}) {
    return Padding(
      padding: const EdgeInsets.only(bottom: 24),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 8),
            child: Text(title, style: const TextStyle(fontSize: 19, fontWeight: FontWeight.w800)),
          ),
          SizedBox(
            height: height,
            child: ListView.separated(
              padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 6),
              scrollDirection: Axis.horizontal,
              itemBuilder: (_, i) => cards[i],
              separatorBuilder: (_, __) => const SizedBox(width: 14),
              itemCount: cards.length,
            ),
          ),
        ],
      ),
    );
  }

  Widget _buildCategoryGrid() {
    if (_gridItems.isEmpty) {
      return const Center(child: Text('Noch keine Einträge in dieser Kategorie.'));
    }
    return GridView.builder(
      padding: const EdgeInsets.all(20),
      itemCount: _gridItems.length,
      gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
        maxCrossAxisExtent: 200,
        childAspectRatio: 0.57,
        crossAxisSpacing: 16,
        mainAxisSpacing: 16,
      ),
      itemBuilder: (_, i) => FocusableMediaCard(
        item: _gridItems[i],
        api: widget.api,
        onTap: () => _openDetail(_gridItems[i].id),
      ),
    );
  }
}
