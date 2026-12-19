use std::collections::HashMap;

use tvos_protocol::{ChannelSummary, EpgProgram, VodCatalogItem, VodEpisode, VodKind, VodSeason};
use tvos_store::RamStore;

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;

struct ChannelSeed {
    id: &'static str,
    number: u32,
    title: &'static str,
    archive_hours: u32,
    categories: &'static [&'static str],
    favourite: bool,
    color: [u8; 4],
    shows: &'static [(&'static str, &'static str)],
}

const CHANNELS: &[ChannelSeed] = &[
    ChannelSeed {
        id: "ch_stb",
        number: 1,
        title: "СТБ HD",
        archive_hours: 168,
        categories: &["main", "g:cinema"],
        favourite: true,
        color: [0x00, 0xD2, 0xC6, 0xFF],
        shows: &[
            ("МастерШеф-14", "Кулінарне шоу · Випуск 12"),
            ("Вікна-новини", "Інформаційний випуск"),
            ("Супермама", "Реаліті-шоу · Тиждень у Києві"),
            ("Холостяк-15. В'ячеслав Кравцов Episode 7", "Прем’єра сезону · Випуск 7"),
            ("Звернення Президента", "Офіційна трансляція"),
        ],
    },
    ChannelSeed {
        id: "ch_1plus1",
        number: 2,
        title: "1+1 HD",
        archive_hours: 168,
        categories: &["main", "g:news"],
        favourite: true,
        color: [0xE6, 0x39, 0x46, 0xFF],
        shows: &[
            ("ТСН. Тиждень", "Підсумковий випуск новин"),
            ("Сніданок з 1+1", "Ранкове шоу"),
            ("Голос країни", "Вокальні бої"),
            ("Світ навиворіт", "Експедиція Дмитра Комарова"),
        ],
    },
    ChannelSeed {
        id: "ch_ictv",
        number: 3,
        title: "ICTV",
        archive_hours: 72,
        categories: &["main", "g:news"],
        favourite: false,
        color: [0xF5, 0x9E, 0x0B, 0xFF],
        shows: &[
            ("Факти ICTV", "Головні новини дня"),
            ("Свобода слова", "Політичне ток-шоу"),
            ("Дизель Шоу", "Концертна програма"),
        ],
    },
    ChannelSeed {
        id: "ch_novyi",
        number: 4,
        title: "Новий канал",
        archive_hours: 168,
        categories: &["main", "g:cinema"],
        favourite: true,
        color: [0x34, 0xD3, 0x99, 0xFF],
        shows: &[
            ("Хто зверху?", "Розважальне ігрове шоу"),
            ("Le Маршрутка", "Тревел-проєкт"),
            ("Пекельна кухня", "Фінал тижня"),
        ],
    },
    ChannelSeed {
        id: "ch_megasport",
        number: 5,
        title: "Мегаспорт",
        archive_hours: 72,
        categories: &["g:sport"],
        favourite: false,
        color: [0x38, 0xBD, 0xF8, 0xFF],
        shows: &[
            ("Ліга чемпіонів: Огляд", "Матчі туру HD"),
            ("Бокс: Чемпіонський бій", "Головна подія вечора"),
            ("Футбольна аналітика", "Студія прямого ефіру"),
        ],
    },
    ChannelSeed {
        id: "ch_discovery",
        number: 6,
        title: "Discovery",
        archive_hours: 72,
        categories: &["g:knowledge"],
        favourite: false,
        color: [0xA7, 0x8B, 0xFA, 0xFF],
        shows: &[
            ("Як це влаштовано", "Промислові технології"),
            ("Золота лихоманка", "Сезон 14 · Клондайк"),
            ("Махінатори", "Реставрація авто"),
        ],
    },
    ChannelSeed {
        id: "ch_eurosport1",
        number: 7,
        title: "Eurosport 1",
        archive_hours: 24,
        categories: &["g:sport"],
        favourite: false,
        color: [0x25, 0x63, 0xEB, 0xFF],
        shows: &[
            ("Теніс: ATP Masters 1000", "Півфінал наживо"),
            ("Велоспорт: Grand Tour", "Гірський етап"),
        ],
    },
    ChannelSeed {
        id: "ch_2plus2",
        number: 8,
        title: "2+2",
        archive_hours: 72,
        categories: &["main", "g:sport", "g:cinema"],
        favourite: false,
        color: [0xFB, 0x71, 0x85, 0xFF],
        shows: &[
            ("Загублений світ", "Документальний детектив"),
            ("Опер за викликом", "Детективний серіал"),
        ],
    },
    ChannelSeed {
        id: "ch_tet",
        number: 9,
        title: "ТЕТ",
        archive_hours: 72,
        categories: &["main", "g:music"],
        favourite: false,
        color: [0xEC, 0x48, 0x99, 0xFF],
        shows: &[
            ("Одного разу під Полтавою", "Комедійний серіал"),
            ("Я люблю Україну", "Сімейна вікторина"),
        ],
    },
    ChannelSeed {
        id: "ch_k1",
        number: 10,
        title: "К1",
        archive_hours: 24,
        categories: &["main", "g:music", "fast"],
        favourite: false,
        color: [0x14, 0xB8, 0xA6, 0xFF],
        shows: &[
            ("Орел і Решка", "Навколосвітня подорож"),
            ("Розсміши коміка", "Гумористичне шоу"),
        ],
    },
    ChannelSeed {
        id: "ch_plusplus",
        number: 11,
        title: "ПлюсПлюс",
        archive_hours: 0,
        categories: &["g:kids"],
        favourite: false,
        color: [0xF9, 0x73, 0x16, 0xFF],
        shows: &[
            ("Мавка та лісові друзі", "Анімаційний серіал"),
            ("Губка Боб", "Мультсеріал · Без архіву"),
        ],
    },
    ChannelSeed {
        id: "ch_natgeo",
        number: 12,
        title: "National Geographic",
        archive_hours: 168,
        categories: &["g:knowledge"],
        favourite: false,
        color: [0xEA, 0xB3, 0x08, 0xFF],
        shows: &[
            ("Космос: простір і час", "Астрофізика та Всесвіт"),
            ("Дика природа Карпат", "Документальний фільм"),
        ],
    },
];

pub struct SeedDataset {
    pub channels: Vec<ChannelSummary>,
    pub epg_programs: Vec<EpgProgram>,
    pub epg_by_channel: HashMap<String, Vec<EpgProgram>>,
    pub contents: Vec<VodCatalogItem>,
}

pub fn build_seed_dataset(anchor_ms: i64) -> SeedDataset {
    let mut channels = Vec::with_capacity(CHANNELS.len());
    let mut epg_programs = Vec::new();
    let mut epg_by_channel: HashMap<String, Vec<EpgProgram>> = HashMap::new();

    for ch in CHANNELS {
        channels.push(ChannelSummary {
            id: ch.id.to_owned(),
            number: ch.number,
            title: ch.title.to_owned(),
            logo_uri: format!("cache://logo/{}", ch.id),
            archive_hours: ch.archive_hours,
            categories: Some(ch.categories.iter().map(|s| (*s).to_owned()).collect()),
            favourite: Some(ch.favourite),
        });

        let mut ch_progs = Vec::new();
        let live_start = anchor_ms - 45 * MINUTE_MS;
        let live_end = anchor_ms + 45 * MINUTE_MS;
        let slot_ms = 60 * MINUTE_MS;

        // 4 past programs within archive window
        for back_idx in (1..=4).rev() {
            let p_start = live_start - (back_idx as i64) * slot_ms;
            let p_end = p_start + slot_ms;
            let (title, subtitle) = ch.shows[(back_idx - 1) % ch.shows.len()];
            ch_progs.push(EpgProgram {
                id: format!("epg_{}_past_{}", ch.id, back_idx),
                channel_id: ch.id.to_owned(),
                title: title.to_owned(),
                subtitle: Some(subtitle.to_owned()),
                start_ms: p_start,
                end_ms: p_end,
                poster_uri: Some(format!("cache://poster/{}_{}", ch.id, back_idx % 4)),
                can_archive: Some(ch.archive_hours > 0),
            });
        }

        // Current live program
        let live_show_idx = if ch.id == "ch_stb" { 3 } else { 0 };
        let (live_title, live_sub) = ch.shows[live_show_idx % ch.shows.len()];
        ch_progs.push(EpgProgram {
            id: format!("epg_{}_live", ch.id),
            channel_id: ch.id.to_owned(),
            title: live_title.to_owned(),
            subtitle: Some(live_sub.to_owned()),
            start_ms: live_start,
            end_ms: live_end,
            poster_uri: Some(format!("cache://poster/{}_live", ch.id)),
            can_archive: Some(ch.archive_hours > 0),
        });

        // 2 upcoming programs
        for fwd_idx in 0..2 {
            let p_start = live_end + (fwd_idx as i64) * HOUR_MS;
            let p_end = p_start + HOUR_MS;
            let (title, subtitle) = ch.shows[(live_show_idx + 1 + fwd_idx) % ch.shows.len()];
            ch_progs.push(EpgProgram {
                id: format!("epg_{}_fwd_{}", ch.id, fwd_idx),
                channel_id: ch.id.to_owned(),
                title: title.to_owned(),
                subtitle: Some(subtitle.to_owned()),
                start_ms: p_start,
                end_ms: p_end,
                poster_uri: Some(format!("cache://poster/{}_fwd_{}", ch.id, fwd_idx)),
                can_archive: Some(false),
            });
        }

        epg_programs.extend(ch_progs.iter().cloned());
        epg_by_channel.insert(ch.id.to_owned(), ch_progs);
    }

    let contents = vec![
        VodCatalogItem {
            id: "vod_dune2".to_owned(),
            kind: VodKind::Movie,
            title: "Дюна: Частина друга".to_owned(),
            subtitle: Some("2024 · Фантастика, Драма".to_owned()),
            description: Some("Пол Атрід об’єднується з фременами Арракіса.".to_owned()),
            poster_uri: "cache://poster/vod_dune2".to_owned(),
            banner_uri: Some("cache://thumb/vod_dune2_banner".to_owned()),
            duration_ms: Some(166 * MINUTE_MS),
            year: Some(2024),
            imdb: Some(8.6),
            channel_title: None,
            published_ms: None,
            view_count: None,
            is_live: None,
            episode_count: None,
            favourite: Some(true),
            seasons: None,
            channel_id: None,
            start_ms: None,
        },
        VodCatalogItem {
            id: "vod_spijmaty".to_owned(),
            kind: VodKind::Series,
            title: "Спіймати Кайдаша".to_owned(),
            subtitle: Some("2020 · Комедія, Драма".to_owned()),
            description: Some("Сучасне прочитання класичної повісті.".to_owned()),
            poster_uri: "cache://poster/vod_spijmaty".to_owned(),
            banner_uri: Some("cache://thumb/vod_spijmaty_banner".to_owned()),
            duration_ms: Some(48 * MINUTE_MS),
            year: Some(2020),
            imdb: Some(8.9),
            channel_title: None,
            published_ms: None,
            view_count: None,
            is_live: None,
            episode_count: Some(2),
            favourite: Some(true),
            seasons: Some(vec![VodSeason {
                number: 1,
                title: "Сезон 1".to_owned(),
                episodes: vec![
                    VodEpisode {
                        id: "ep_sk_s1e1".to_owned(),
                        number: 1,
                        title: "Мотря і Карпо".to_owned(),
                        duration_ms: 48 * MINUTE_MS,
                        poster_uri: Some("cache://thumb/ep_sk_1".to_owned()),
                        coming_soon: None,
                    },
                    VodEpisode {
                        id: "ep_sk_s1e2".to_owned(),
                        number: 2,
                        title: "Дві господині".to_owned(),
                        duration_ms: 47 * MINUTE_MS,
                        poster_uri: Some("cache://thumb/ep_sk_2".to_owned()),
                        coming_soon: None,
                    },
                ],
            }]),
            channel_id: None,
            start_ms: None,
        },
        VodCatalogItem {
            id: "yt_carpathians_4k".to_owned(),
            kind: VodKind::YoutubeVideo,
            title: "Карпати з висоти пташиного польоту · Осіння Чорногора".to_owned(),
            subtitle: Some("24 хв · Документальний фільм".to_owned()),
            description: Some("Подорож Чорногірським хребтом.".to_owned()),
            poster_uri: "cache://thumb/yt_carpathians_4k".to_owned(),
            banner_uri: None,
            duration_ms: Some(24 * MINUTE_MS),
            year: None,
            imdb: None,
            channel_title: Some("Ukraїner".to_owned()),
            published_ms: Some(anchor_ms - 14 * HOUR_MS),
            view_count: Some(412_000),
            is_live: None,
            episode_count: None,
            favourite: Some(true),
            seasons: None,
            channel_id: None,
            start_ms: None,
        },
    ];

    SeedDataset {
        channels,
        epg_programs,
        epg_by_channel,
        contents,
    }
}

/// Seeds `RamStore` with initial channels, EPG slices, and deterministic WebP channel logos.
pub fn populate_ram_store(ram: &RamStore, dataset: &SeedDataset) {
    let _ = ram.set_channels(dataset.channels.clone());
    for (cid, progs) in &dataset.epg_by_channel {
        let _ = ram.put_epg_slice(cid, progs.clone());
    }

    // Encode crisp 16x16 WebP logos for every channel so GET /cache/logo/<id> serves real WebP.
    let w = 16u32;
    let h = 16u32;
    for seed in CHANNELS {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let border = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                if border {
                    rgba.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
                } else {
                    rgba.extend_from_slice(&seed.color);
                }
            }
        }
        let uri = format!("cache://logo/{}", seed.id);
        let _ = ram.put_logo_rgba(&uri, w, h, &rgba);
    }
}
