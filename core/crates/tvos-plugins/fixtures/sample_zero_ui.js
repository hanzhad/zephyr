tvos.register(function (query) {
  tvos.log("query mode=" + query.mode);
  if (query.mode === tvos.modes.TV_ARCHIVE) {
    return {
      mode: "tv_archive",
      channels: [
        {
          id: "ch_demo_1",
          number: 1,
          title: "Demo TV HD",
          logoUri: "cache://logo/ch_demo_1.webp",
          archiveHours: 168,
          categories: ["main"]
        }
      ],
      programs: [
        {
          id: "epg_101",
          channelId: "ch_demo_1",
          title: "Evening News",
          startMs: 1700000000000,
          endMs: 1700003600000,
          canArchive: true
        }
      ],
      total: 1,
      offset: 0
    };
  }
  return {
    mode: "vod_cinema",
    items: [
      {
        id: "vod_55",
        kind: "movie",
        title: "Sample Cinema",
        posterUri: "https://cdn.example.test/poster.jpg",
        durationMs: 5400000,
        year: 2024,
        imdb: 7.9
      }
    ],
    total: 1,
    offset: 0
  };
});
