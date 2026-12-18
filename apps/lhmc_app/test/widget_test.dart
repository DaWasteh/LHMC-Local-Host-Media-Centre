import 'package:flutter_test/flutter_test.dart';
import 'package:lhmc_app/models/lhmc_models.dart';

void main() {
  test('parses MediaItemSummary JSON cleanly', () {
    final item = MediaItemSummary.fromJson({
      'id': 'm1',
      'kind': 'anime',
      'title': 'Sousou no Frieren',
      'release_year': 2023,
      'genres': ['Fantasy', 'Adventure'],
      'has_online_files': true,
      'file_count': 28,
      'episode_count': 28,
    });
    expect(item.title, 'Sousou no Frieren');
    expect(item.kind, 'anime');
    expect(item.episodeCount, 28);
  });
}
