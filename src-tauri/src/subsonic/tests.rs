    use super::*;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn server_with(body: &str) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/ping"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        server
    }

    fn fixed_client(base: &str) -> Client {
        // Fixed salt so stream_url assertions are deterministic.
        Client::new_fixed(
            base,
            Auth { user: "u1".into(), password: "s3cret".into() },
            "deadbe",
        )
    }

    #[test]
    fn token_is_md5_of_password_plus_salt() {
        let auth = Auth { user: "u".into(), password: "s3cret".into() };
        let salt = "abcdef";
        // md5("s3cret" ++ "abcdef"), lower hex — Subsonic token protocol.
        assert_eq!(auth_token(&auth, salt), "6596b5eb39892486ed91ec10460e795b");
    }

    #[tokio::test]
    async fn get_album_list2_returns_albums_with_covers() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getAlbumList2"))
            .and(query_param("type", "alphabeticalByName"))
            .and(query_param("size", "500"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{
                  "subsonic-response": {
                    "status": "ok",
                    "version": "1.16.1",
                    "albumList2": {
                      "album": [
                        {"id":"a1","name":"Best","title":null,"artist":"Aniplex","coverArt":"al-a1"},
                        {"id":"a2","title":"Other","artist":"Ado","coverArt":"al-a2"}
                      ]
                    }
                  }
                }"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let albums = client.get_album_list2(5000, 0).await.unwrap();
        assert_eq!(albums.len(), 2);
        assert_eq!(albums[0].title, "Best", "name falls back when title is null");
        assert_eq!(albums[0].cover_art.as_deref(), Some("al-a1"));
        assert_eq!(albums[1].artist.as_deref(), Some("Ado"));
    }

    #[tokio::test]
    async fn get_artist_tolerates_null_title_with_name_real_payload() {
        // Captured from the user's live Navidrome (2026-11-06): getArtist
        // album items carry `"title": null` + `"name"`. Previously the whole
        // item failed to parse and the artist grid came out empty.
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getArtist"))
            .and(query_param("id", "05uz"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{
                  "subsonic-response": {
                    "status": "ok",
                    "version": "1.16.1",
                    "artist": {
                      "id": "05uz",
                      "name": "Ai Higuchi",
                      "album": [
                        {
                          "id": "5inK",
                          "name": "Attack on Titan: Final Season - Akuma no Ko",
                          "title": null,
                          "artist": "Ai Higuchi",
                          "coverArt": "al-5inK_6aa2cd46",
                          "songCount": 2
                        }
                      ]
                    }
                  }
                }"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let albums = client.get_artist("05uz").await.unwrap();
        assert_eq!(albums.len(), 1, "title:null items must still parse");
        assert_eq!(albums[0].title, "Attack on Titan: Final Season - Akuma no Ko");
        assert_eq!(albums[0].cover_art.as_deref(), Some("al-5inK_6aa2cd46"));
    }

    #[tokio::test]
    async fn playlist_add_and_remove_tracks_hit_update_endpoint() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/updatePlaylist"))
            .and(query_param("playlistId", "pl-1"))
            .and(query_param("songIdToAdd", "30"))
            .and(query_param("songIdToAdd", "31"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/rest/updatePlaylist"))
            .and(query_param("playlistId", "pl-1"))
            .and(query_param("songIndexToRemove", "2"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        client
            .playlist_add_tracks("pl-1", &["30".into(), "31".into()])
            .await
            .unwrap();
        client.playlist_remove_index("pl-1", 2).await.unwrap();
    }

    #[tokio::test]
    async fn rename_playlist_hits_update_endpoint() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/updatePlaylist"))
            .and(query_param("playlistId", "pl-1"))
            .and(query_param("name", "New Name"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        client.rename_playlist("pl-1", "New Name").await.unwrap();
    }

    #[tokio::test]
    async fn starred_songs_parse() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getStarred2"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1","starred2":{"song":[{"id":"30","title":"Dried Flowers","artist":"Ado","duration":288}]}}}"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let songs = client.get_starred().await.unwrap();
        assert_eq!(songs.len(), 1);
        assert_eq!(songs[0].title, "Dried Flowers");
    }

    #[tokio::test]
    async fn radio_stations_parse() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getInternetRadioStations"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1","internetRadioStations":{"internetRadioStation":[{"id":"r1","name":"Radio One","streamUrl":"http://stream.example/1"}]}}}"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let stations = client.get_radio_stations().await.unwrap();
        assert_eq!(stations.len(), 1);
        assert_eq!(stations[0].stream_url, "http://stream.example/1");
    }

    #[tokio::test]
    async fn music_folders_parse_and_scope_artist_and_search_requests() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getMusicFolders"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1","musicFolders":{"musicFolder":[{"id":"1","name":"Music"},{"id":"2"}]}}}"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/rest/getArtists"))
            .and(query_param("musicFolderId", "2"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1","artists":{"index":[{"name":"A","artist":[{"id":"a1","name":"Artist One"}]}]}}}"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/rest/search3"))
            .and(query_param("musicFolderId", "2"))
            .and(query_param("query", "ado"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1","searchResult3":{"artist":[],"album":[],"song":[]}}}"#,
            ))
            .mount(&server)
            .await;

        let client = fixed_client(&server.uri());
        let folders = client.get_music_folders().await.unwrap();
        assert_eq!(folders.len(), 2);
        assert_eq!(folders[0].name.as_deref(), Some("Music"));
        assert!(folders[1].name.is_none());

        let artists = client.get_artists_in(Some("2")).await.unwrap();
        assert_eq!(artists.artists[0].name, "Artist One");

        let results = client.search3_in("ado", Some("2")).await.unwrap();
        assert!(results.artist.is_empty());
    }

    #[tokio::test]
    async fn radio_station_create_update_delete_hit_the_right_endpoints() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/createInternetRadioStation"))
            .and(query_param("name", "Jazz FM"))
            .and(query_param("streamUrl", "http://stream.example/jazz"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/rest/updateInternetRadioStation"))
            .and(query_param("id", "r1"))
            .and(query_param("name", "Jazz FM 2"))
            .and(query_param("streamUrl", "http://stream.example/jazz2"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/rest/deleteInternetRadioStation"))
            .and(query_param("id", "r1"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            ))
            .expect(1)
            .mount(&server)
            .await;

        let client = fixed_client(&server.uri());
        client
            .create_radio_station("Jazz FM", "http://stream.example/jazz")
            .await
            .unwrap();
        client
            .update_radio_station("r1", "Jazz FM 2", "http://stream.example/jazz2")
            .await
            .unwrap();
        client.delete_radio_station("r1").await.unwrap();
    }

    #[tokio::test]
    async fn star_and_scrobble_hit_the_right_endpoints() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/star"))
            .and(query_param("id", "30"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/rest/unstar"))
            .and(query_param("id", "31"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/rest/scrobble"))
            .and(query_param("id", "30"))
            .and(query_param("submission", "true"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        client.set_starred("30", true).await.unwrap();
        client.set_starred("31", false).await.unwrap();
        client.scrobble("30", true).await.unwrap();
    }

    #[tokio::test]
    async fn get_playlists_parses_summaries() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getPlaylists"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{
                  "subsonic-response": {
                    "status": "ok",
                    "version": "1.16.1",
                    "playlists": {
                      "playlist": [
                        { "id": "pl-1", "name": "Chill", "songCount": 42, "duration": 9000 },
                        { "id": "pl-2", "name": "Road", "songCount": 3 }
                      ]
                    }
                  }
                }"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let list = client.get_playlists().await.unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "pl-1");
        assert_eq!(list[0].name, "Chill");
        assert_eq!(list[0].song_count, 42);
        assert_eq!(list[1].song_count, 3);
    }

    #[tokio::test]
    async fn get_playlist_parses_entries() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getPlaylist"))
            .and(query_param("id", "pl-1"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{
                  "subsonic-response": {
                    "status": "ok",
                    "version": "1.16.1",
                    "playlist": {
                      "id": "pl-1",
                      "name": "Chill",
                      "entry": [
                        { "id": "30", "title": "Bei mir", "artist": "Bix", "duration": 230 },
                        { "id": "31", "title": "Get Things Straight" }
                      ]
                    }
                  }
                }"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let pl = client.get_playlist("pl-1").await.unwrap();
        assert_eq!(pl.name, "Chill");
        assert_eq!(pl.entries.len(), 2);
        assert_eq!(pl.entries[1].title, "Get Things Straight");
    }

    #[tokio::test]
    async fn create_playlist_sends_name_and_song_ids() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/createPlaylist"))
            .and(query_param("name", "Road"))
            .and(query_param("songId", "30"))
            .and(query_param("songId", "31"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl-9","name":"Road","entry":[]}}}"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        client
            .create_playlist("Road", &["30".into(), "31".into()])
            .await
            .expect("create must succeed");
    }

    #[test]
    fn new_rejects_base_url_without_scheme() {
        assert!(Client::new("not-a-url", Auth { user: "u".into(), password: "p".into() }).is_err());
    }

    #[tokio::test]
    async fn ping_ok_returns_server_version() {
        let server = server_with(
            r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#,
        )
        .await;
        let client = fixed_client(&server.uri());
        assert_eq!(client.ping().await.unwrap(), "1.16.1");
    }

    #[tokio::test]
    async fn ping_failed_maps_error_payload() {
        let server = server_with(
            r#"{"subsonic-response":{"status":"failed","error":{"code":40,"message":"Wrong username or password."}}}"#,
        )
        .await;
        let client = fixed_client(&server.uri());
        let err = client.ping().await.unwrap_err();
        match err {
            SubsonicError::Server { code, message } => {
                assert_eq!(code, 40);
                assert_eq!(message, "Wrong username or password.");
            }
            other => panic!("expected server error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn get_artist_parses_flattened_albums() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getArtist"))
            .and(query_param("id", "ar-9"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{
                  "subsonic-response": {
                    "status": "ok",
                    "version": "1.16.1",
                    "artist": {
                      "id": "ar-9",
                      "name": "Blue Six",
                      "album": [
                        { "id": "al-1", "title": "Anthology", "coverArt": "al-1" },
                        { "id": "al-2", "title": "Nightclub" }
                      ]
                    }
                  }
                }"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let albums = client.get_artist("ar-9").await.unwrap();
        assert_eq!(albums.len(), 2);
        assert_eq!(albums[0].title, "Anthology");
        assert_eq!(albums[0].cover_art.as_deref(), Some("al-1"));
    }

    #[tokio::test]
    async fn get_artist_parses_navidrome_style_albums() {
        // Navidrome spells getArtist albums with `name` and no `title`.
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getArtist"))
            .and(query_param("id", "ar-9"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{
                  "subsonic-response": {
                    "status": "ok",
                    "version": "1.16.1",
                    "artist": {
                      "id": "ar-9",
                      "name": "Blue Six",
                      "album": [
                        {
                          "id": "al-1",
                          "name": "Anthology",
                          "artist": "Blue Six",
                          "coverArt": "al-1",
                          "year": 2005
                        }
                      ]
                    }
                  }
                }"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let albums = client.get_artist("ar-9").await.unwrap();
        assert_eq!(albums.len(), 1, "albums with name-only must parse");
        assert_eq!(albums[0].title, "Anthology");
        assert_eq!(albums[0].cover_art.as_deref(), Some("al-1"));
    }

    #[tokio::test]
    async fn get_album_parses_songs_and_cover() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getAlbum"))
            .and(query_param("id", "al-1"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1","album":{"id":"al-1","title":"Anthology","artist":"Blue Six","coverArt":"al-1","song":[{"id":"30","title":"Bei mir","track":1,"duration":230}]}}}"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let album = client.get_album("al-1").await.unwrap();
        assert_eq!(album.title, "Anthology");
        assert_eq!(album.cover_art.as_deref(), Some("al-1"));
        assert_eq!(album.songs.len(), 1);
        assert_eq!(album.songs[0].title, "Bei mir");
        assert_eq!(album.songs[0].track, Some(1));
    }

    #[tokio::test]
    async fn get_artists_parses_flattened_artists() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/getArtists"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{
                  "subsonic-response": {
                    "status": "ok",
                    "version": "1.16.1",
                    "artists": {
                      "index": [
                        {
                          "name": "B",
                          "artist": [
                            { "id": "4", "name": "Blue Six" },
                            { "id": "9", "name": "Boozoo Bajou" }
                          ]
                        }
                      ]
                    }
                  }
                }"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let artists = client.get_artists().await.unwrap();
        assert_eq!(artists.artists.len(), 2);
        assert_eq!(artists.artists[0].name, "Blue Six");
        assert_eq!(artists.artists[1].id, "9");
    }

    #[tokio::test]
    async fn search3_parses_grouped_results() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/rest/search3"))
            .and(query_param("query", "blue"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"subsonic-response":{"status":"ok","version":"1.16.1","searchResult3":{"artist":[{"id":"5","name":"Blues"}],"album":[],"song":[]}}}"#,
            ))
            .mount(&server)
            .await;
        let client = fixed_client(&server.uri());
        let result = client.search3("blue").await.unwrap();
        assert_eq!(result.artist.len(), 1);
        assert_eq!(result.artist[0].name, "Blues");
    }

    #[test]
    fn cover_url_asks_reasonable_size() {
        let url = fixed_client("http://localhost:4533").cover_url("al-1").unwrap();
        let parsed = reqwest::Url::parse(&url).unwrap();
        let get = |key: &str| {
            parsed
                .query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        assert_eq!(get("id").as_deref(), Some("al-1"));
        assert_eq!(get("size").as_deref(), Some("512"));
        // Auth params must also be present on cover art URLs.
        assert_eq!(get("u").as_deref(), Some("u1"));
        assert_eq!(get("s").as_deref(), Some("deadbe"));
    }

    #[test]
    fn stream_url_contains_auth_and_transcoding() {
        // Pure URL building: no server involved.
        let url = fixed_client("http://localhost:4533").stream_url("30").unwrap();
        let parsed = reqwest::Url::parse(&url).unwrap();
        let get = |key: &str| {
            parsed
                .query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        assert_eq!(get("u").as_deref(), Some("u1"));
        assert_eq!(get("id").as_deref(), Some("30"));
        assert_eq!(get("c").as_deref(), Some(CLIENT_NAME));
        assert_eq!(get("v").as_deref(), Some(API_VERSION));
        assert_eq!(get("f").as_deref(), Some("json"));
        assert_eq!(get("s").as_deref(), Some("deadbe"));
        assert_eq!(get("t").as_deref(), Some("e974e7db9272abf631a461d653669745"));
        assert_eq!(get("format").as_deref(), Some("mp3"));

        // Raw fallback URL: same auth, no transcode request.
        let raw_client = fixed_client("http://localhost:4533");
        let raw = reqwest::Url::parse(&raw_client.stream_url_raw("30").unwrap()).unwrap();
        let raw_params: Vec<(String, String)> = raw
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert!(raw_params.iter().all(|(k, _)| k != "format"));
        assert!(raw_params
            .iter()
            .any(|(k, v)| k == "id" && v == "30"));

        // Seek by reopening the stream: timeOffset is appended, 0 omits it.
        let at = reqwest::Url::parse(&raw_client.stream_url_at("30", 73).unwrap()).unwrap();
        assert!(at
            .query_pairs()
            .any(|(k, v)| k == "timeOffset" && v == "73"));
        let at_zero = reqwest::Url::parse(&raw_client.stream_url_at("30", 0).unwrap()).unwrap();
        assert!(at_zero.query_pairs().all(|(k, _)| k != "timeOffset"));
    }
