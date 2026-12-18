import 'dart:convert';
import 'package:http/http.dart' as http;
import 'package:shared_preferences/shared_preferences.dart';
import '../models/lhmc_models.dart';

class LhmcApiClient {
  static const _prefServerUrl = 'lhmc_server_url';
  static const _prefDeviceId = 'lhmc_device_id';
  static const _prefProfileId = 'lhmc_profile_id';

  String baseUrl = 'http://127.0.0.1:8484';
  String deviceId = 'flutter-native';
  String profileId = 'basti';
  String? parentToken;

  Map<String, String> get _headers => {
        'X-LHMC-Profile': profileId,
        if (parentToken != null) 'X-LHMC-Parent-Token': parentToken!,
      };

  Map<String, String> get _jsonHeaders => {
        'Content-Type': 'application/json',
        'X-LHMC-Profile': profileId,
        if (parentToken != null) 'X-LHMC-Parent-Token': parentToken!,
      };

  Future<void> init() async {
    final prefs = await SharedPreferences.getInstance();
    baseUrl = prefs.getString(_prefServerUrl) ?? baseUrl;
    profileId = prefs.getString(_prefProfileId) ?? profileId;
    var id = prefs.getString(_prefDeviceId);
    if (id == null) {
      id = 'flutter-${DateTime.now().millisecondsSinceEpoch}';
      await prefs.setString(_prefDeviceId, id);
    }
    deviceId = id;
  }

  Future<void> setProfileId(String id) async {
    profileId = id;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(_prefProfileId, id);
  }

  Future<List<ProfileRecord>> listProfiles() async {
    final res = await http.get(Uri.parse('$baseUrl/api/v1/profiles'), headers: _headers);
    _ensureOk(res);
    final list = jsonDecode(res.body) as List;
    return list.map((e) => ProfileRecord.fromJson(e as Map<String, dynamic>)).toList();
  }

  Future<bool> toggleWatchlist(String mediaId, {String? targetProfileId}) async {
    final res = await http.post(
      Uri.parse('$baseUrl/api/v1/watchlist/${Uri.encodeComponent(mediaId)}/toggle'),
      headers: _jsonHeaders,
      body: jsonEncode({if (targetProfileId != null) 'profile_id': targetProfileId}),
    );
    _ensureOk(res);
    final data = jsonDecode(res.body) as Map<String, dynamic>;
    return data['in_watchlist'] == true;
  }

  Future<void> setServerUrl(String url) async {
    final clean = url.trim().replaceAll(RegExp(r'/+$'), '');
    baseUrl = clean;
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(_prefServerUrl, clean);
  }

  Future<bool> isParentalPinRequired() async {
    final res = await http.get(Uri.parse('$baseUrl/api/v1/parental/pin-state'), headers: _headers);
    _ensureOk(res);
    final data = jsonDecode(res.body) as Map<String, dynamic>;
    return data['pin_required_for_adults'] == true;
  }

  Future<bool> verifyParentalPin(String pin) async {
    final res = await http.post(
      Uri.parse('$baseUrl/api/v1/parental/verify-pin'),
      headers: _jsonHeaders,
      body: jsonEncode({'pin': pin}),
    );
    if (res.statusCode == 429) {
      throw Exception('Zu viele Fehlversuche – bitte kurz warten');
    }
    _ensureOk(res);
    final data = jsonDecode(res.body) as Map<String, dynamic>;
    if (data['valid'] == true) {
      final tok = data['parent_token'];
      if (tok is String && tok.isNotEmpty) parentToken = tok;
      return true;
    }
    return false;
  }

  String artworkUrl(String mediaId, {String kind = 'poster', int? width = 360}) {
    final q = width != null ? '?w=$width' : '';
    return '$baseUrl/api/v1/media/${Uri.encodeComponent(mediaId)}/artwork/$kind$q';
  }

  String previewUrl(String fileId, {int? width = 360}) {
    final q = width != null ? '?w=$width' : '';
    return '$baseUrl/api/v1/media-files/${Uri.encodeComponent(fileId)}/preview$q';
  }

  String resolveUrl(String path) => path.startsWith('http') ? path : '$baseUrl$path';

  Future<HomeShelves> getHome() async {
    final res = await http.get(Uri.parse('$baseUrl/api/v1/home'), headers: _headers);
    _ensureOk(res);
    return HomeShelves.fromJson(jsonDecode(res.body) as Map<String, dynamic>);
  }

  Future<List<MediaItemSummary>> queryMedia({String? kind, String? q}) async {
    final qp = <String, String>{'limit': '50000'};
    if (kind != null) qp['kind'] = kind;
    if (q != null && q.trim().isNotEmpty) qp['q'] = q.trim();
    final uri = Uri.parse('$baseUrl/api/v1/media').replace(queryParameters: qp);
    final res = await http.get(uri, headers: _headers);
    _ensureOk(res);
    final list = jsonDecode(res.body) as List;
    return list.map((e) => MediaItemSummary.fromJson(e as Map<String, dynamic>)).toList();
  }

  Future<MediaItemDetail> getMediaDetail(String mediaId) async {
    final res = await http.get(
      Uri.parse('$baseUrl/api/v1/media/${Uri.encodeComponent(mediaId)}'),
      headers: _headers,
    );
    _ensureOk(res);
    return MediaItemDetail.fromJson(jsonDecode(res.body) as Map<String, dynamic>);
  }

  /// Requests native Direct Play (`native_mpv`) so `media_kit` (`libmpv` + `libass`) plays MKV,
  /// 10-bit HEVC, AV1, multi-audio, and styled anime `.ass` subtitles directly with zero transcode!
  Future<PlaybackSession> createNativePlaybackSession(String mediaFileId) async {
    final res = await http.post(
      Uri.parse('$baseUrl/api/v1/playback/session'),
      headers: _jsonHeaders,
      body: jsonEncode({
        'media_file_id': mediaFileId,
        'client_preset': 'native_mpv',
      }),
    );
    _ensureOk(res);
    return PlaybackSession.fromJson(jsonDecode(res.body) as Map<String, dynamic>);
  }

  Future<void> saveProgress({
    required String contentHash,
    required int positionMs,
    required int durationMs,
    bool? completed,
  }) async {
    final res = await http.put(
      Uri.parse('$baseUrl/api/v1/progress/${Uri.encodeComponent(contentHash)}'),
      headers: _jsonHeaders,
      body: jsonEncode({
        'position_ms': positionMs,
        'duration_ms': durationMs,
        if (completed != null) 'completed': completed,
        'device_id': deviceId,
        'client_updated_at_ms': DateTime.now().millisecondsSinceEpoch,
      }),
    );
    _ensureOk(res);
  }

  Future<void> saveRating({
    required String mediaId,
    double? score10,
    required bool isFavorite,
    required bool isMasterpiece,
    String? notes,
  }) async {
    final res = await http.put(
      Uri.parse('$baseUrl/api/v1/media/${Uri.encodeComponent(mediaId)}/rating'),
      headers: _jsonHeaders,
      body: jsonEncode({
        'score_10': score10,
        'is_favorite': isFavorite,
        'is_masterpiece': isMasterpiece,
        'notes': notes,
      }),
    );
    _ensureOk(res);
  }

  Future<bool> fetchSingleMetadata(String mediaId, {bool embedInAudioTags = false}) async {
    final res = await http.post(
      Uri.parse('$baseUrl/api/v1/media/${Uri.encodeComponent(mediaId)}/metadata/fetch'),
      headers: _jsonHeaders,
      body: jsonEncode({
        'force_online': false,
        'embed_in_audio_tags': embedInAudioTags,
      }),
    );
    _ensureOk(res);
    final data = jsonDecode(res.body) as Map<String, dynamic>;
    return data['updated'] == true;
  }

  void _ensureOk(http.Response res) {
    if (res.statusCode < 200 || res.statusCode >= 300) {
      throw Exception('LHMC API ${res.statusCode}: ${res.body}');
    }
  }
}
