import type {
  CastStateSnapshot,
  CatalogMetaOption,
  ChannelSummary,
  EpgProgram,
  LocaleCode,
  OnboardingDoc,
  QuickResumeCapsule,
  SystemStateSnapshot,
  VodCatalogItem,
} from '@tvos/protocol';

export const DEFAULT_DEMO_ANCHOR_MS = Date.UTC(2026, 2, 15, 18, 30, 0);

const HOUR_MS = 3_600_000;
const MINUTE_MS = 60_000;
const DAY_MS = 24 * HOUR_MS;

export interface DemoDataset {
  anchorMs: number;
  channels: ChannelSummary[];
  epgPrograms: EpgProgram[];
  vodItems: VodCatalogItem[];
  showItems: VodCatalogItem[];
  youtubeItems: VodCatalogItem[];
  ytFolderChildren: Record<string, VodCatalogItem[]>;
  ytSectionIds: Record<string, string[]>;
  itemGenres: Record<string, string[]>;
  itemPopularity: Record<string, number>;
  quickResumeCapsules: QuickResumeCapsule[];
  system: SystemStateSnapshot;
  cast: CastStateSnapshot;
  onboardingDocs: OnboardingDoc[];
}

export interface NextUpResolution {
  seasonNumber: number;
  episode: NonNullable<VodCatalogItem['seasons']>[number]['episodes'][number];
  resumePositionMs: number;
  mode: 'resume' | 'next' | 'start';
}

interface ChannelBlueprint {
  id: string;
  number: number;
  title: string;
  archiveHours: number;
  categories: string[];
  favourite?: boolean;
  shows: Array<{ title: string; subtitle: string }>;
}

/**
 * 12 Ukrainian/Russian/International channels spanning archive hours (0, 24, 72, 168)
 * and the 9-tab SWEET.TV channel taxonomy (main, g:cinema, g:knowledge, g:kids,
 * g:sport, g:news, g:music, fast, all).
 */
const CHANNEL_BLUEPRINTS: readonly ChannelBlueprint[] = [
  {
    id: 'ch_stb',
    number: 1,
    title: 'СТБ HD',
    archiveHours: 168,
    categories: ['main', 'g:cinema'],
    favourite: true,
    shows: [
      { title: 'МастерШеф-14', subtitle: 'Кулінарне шоу · Випуск 12' },
      { title: 'Вікна-новини', subtitle: 'Інформаційний випуск' },
      { title: 'Супермама', subtitle: 'Реаліті-шоу · Тиждень у Києві' },
      { title: 'Таємниці ДНК', subtitle: 'Соціальний проєкт' },
      { title: 'Неймовірна правда про зірок', subtitle: 'Дайджест подій' },
    ],
  },
  {
    id: 'ch_1plus1',
    number: 2,
    title: '1+1',
    archiveHours: 168,
    categories: ['main', 'g:news'],
    favourite: true,
    shows: [
      { title: 'ТСН. Тиждень', subtitle: 'Підсумковий випуск новин' },
      { title: 'Сніданок з 1+1', subtitle: 'Ранкове шоу' },
      { title: 'Голос країни', subtitle: 'Вокальні бої' },
      { title: 'Світ навиворіт', subtitle: 'Експедиція Дмитра Комарова' },
    ],
  },
  {
    id: 'ch_ictv',
    number: 3,
    title: 'ICTV',
    archiveHours: 72,
    categories: ['main', 'g:news'],
    shows: [
      { title: 'Факти ICTV', subtitle: 'Головні новини дня' },
      { title: 'Свобода слова', subtitle: 'Політичне ток-шоу' },
      { title: 'Дизель Шоу', subtitle: 'Концертна програма' },
      { title: 'Надзвичайні новини', subtitle: 'Спецвипуск' },
    ],
  },
  {
    id: 'ch_novyi',
    number: 4,
    title: 'Новий канал',
    archiveHours: 168,
    categories: ['main', 'g:cinema'],
    favourite: true,
    shows: [
      { title: 'Хто зверху?', subtitle: 'Розважальне ігрове шоу' },
      { title: 'Le Маршрутка', subtitle: 'Тревел-проєкт Лесі Нікітюк' },
      { title: 'Аферисти в сітях', subtitle: 'Розслідування' },
      { title: 'Пекельна кухня', subtitle: 'Фінал тижня' },
    ],
  },
  {
    id: 'ch_megasport',
    number: 5,
    title: 'Мегаспорт',
    archiveHours: 72,
    categories: ['g:sport'],
    shows: [
      { title: 'Ліга чемпіонів: Огляд', subtitle: 'Матчі туру HD' },
      { title: 'Бокс: Чемпіонський бій', subtitle: 'Головна подія вечора' },
      { title: 'Футбольна аналітика', subtitle: 'Студія прямого ефіру' },
      { title: 'Баскетбол: Євроліга', subtitle: 'Повтор матчу' },
    ],
  },
  {
    id: 'ch_discovery',
    number: 6,
    title: 'Discovery',
    archiveHours: 72,
    categories: ['g:knowledge'],
    shows: [
      { title: 'Як це влаштовано', subtitle: 'Промислові технології' },
      { title: 'Золота лихоманка', subtitle: 'Сезон 14 · Клондайк' },
      { title: 'Махінатори', subtitle: 'Реставрація класичних авто' },
      { title: 'Вижити за будь-яку ціну', subtitle: 'Спецвипуск' },
    ],
  },
  {
    id: 'ch_eurosport1',
    number: 7,
    title: 'Eurosport 1',
    archiveHours: 24,
    categories: ['g:sport'],
    shows: [
      { title: 'Теніс: ATP Masters 1000', subtitle: 'Півфінал наживо' },
      { title: 'Велоспорт: Grand Tour', subtitle: 'Гірський етап' },
      { title: 'Снукер: World Championship', subtitle: 'Вирішальна сесія' },
      { title: 'Лижні перегони: Кубок світу', subtitle: 'Спринт' },
    ],
  },
  {
    id: 'ch_2plus2',
    number: 8,
    title: '2+2',
    archiveHours: 72,
    categories: ['main', 'g:sport', 'g:cinema'],
    shows: [
      { title: 'Загублений світ', subtitle: 'Документальний детектив' },
      { title: 'Спецкор', subtitle: 'Оперативний репортаж' },
      { title: 'Опер за викликом', subtitle: 'Детективний серіал' },
      { title: 'ПроФутбол Digital', subtitle: 'Огляд української ліги' },
    ],
  },
  {
    id: 'ch_tet',
    number: 9,
    title: 'ТЕТ',
    archiveHours: 72,
    categories: ['main', 'g:music'],
    shows: [
      { title: 'Одного разу під Полтавою', subtitle: 'Комедійний серіал' },
      { title: 'Я люблю Україну', subtitle: 'Сімейна вікторина' },
      { title: 'Ближче до зірок', subtitle: 'Шоу-бізнес дайджест' },
      { title: 'Богиня шопінгу', subtitle: 'Модне змагання' },
    ],
  },
  {
    id: 'ch_k1',
    number: 10,
    title: 'К1',
    archiveHours: 24,
    categories: ['main', 'g:music', 'fast'],
    shows: [
      { title: 'Орел і Решка', subtitle: 'Навколосвітня подорож' },
      { title: 'Розсміши коміка', subtitle: 'Гумористичне шоу' },
      { title: 'Круче всіх', subtitle: 'Шоу талантів' },
      { title: 'Вечірній кінозал', subtitle: 'Комедія вихідного дня' },
    ],
  },
  {
    id: 'ch_plusplus',
    number: 11,
    title: 'ПлюсПлюс',
    archiveHours: 0,
    categories: ['g:kids'],
    shows: [
      { title: 'Мавка та лісові друзі', subtitle: 'Анімаційний серіал' },
      { title: 'Корисні підказки', subtitle: 'Пізнавальний мультфільм' },
      { title: 'Губка Боб', subtitle: 'Мультсеріал · Без архіву' },
      { title: 'Казка з татом', subtitle: 'Вечірня казка' },
    ],
  },
  {
    id: 'ch_natgeo',
    number: 12,
    title: 'National Geographic',
    archiveHours: 168,
    categories: ['g:knowledge'],
    shows: [
      { title: 'Космос: простір і час', subtitle: 'Астрофізика та Всесвіт' },
      { title: 'Розслідування авіакатастроф', subtitle: 'Технічна експертиза' },
      { title: 'Дика природа Карпат', subtitle: 'Документальний фільм' },
      { title: 'Секрети стародавнього Єгипту', subtitle: 'Археологічна експедиція' },
    ],
  },
];

export function createDemoChannels(favouritesSet?: ReadonlySet<string>): ChannelSummary[] {
  return CHANNEL_BLUEPRINTS.map((bp) => ({
    id: bp.id,
    number: bp.number,
    title: bp.title,
    logoUri: `cache://logo/${bp.id}`,
    archiveHours: bp.archiveHours,
    categories: [...bp.categories],
    favourite: favouritesSet ? favouritesSet.has(`ch:${bp.id}`) : Boolean(bp.favourite),
  }));
}

export function createDemoEpg(
  channels: readonly ChannelSummary[],
  anchorMs: number
): EpgProgram[] {
  const programs: EpgProgram[] = [];
  // Span slightly past 7 days back so even 168h archive channels include expired rows (canArchive: false)
  const startWindowMs = anchorMs - 7 * DAY_MS - 3 * HOUR_MS;
  const endWindowMs = anchorMs + DAY_MS;
  const slotMs = 90 * MINUTE_MS;

  for (const ch of channels) {
    const bp = CHANNEL_BLUEPRINTS.find((b) => b.id === ch.id);
    const shows = bp?.shows ?? [{ title: ch.title, subtitle: 'Прямий ефір' }];
    const archiveCutoffMs =
      ch.archiveHours > 0 ? anchorMs - ch.archiveHours * HOUR_MS : Number.POSITIVE_INFINITY;

    const isArchiveEligible = (pStart: number, pEnd: number): boolean => {
      if (ch.archiveHours <= 0) return false;
      if (pStart > anchorMs) return false; // future programme has not aired yet
      return pEnd > archiveCutoffMs;
    };

    if (ch.id === 'ch_stb') {
      const liveStart = anchorMs - 45 * MINUTE_MS;
      const liveEnd = anchorMs + 45 * MINUTE_MS;
      const nextEnd = liveEnd + 30 * MINUTE_MS;

      let cursor = liveStart;
      let backIdx = 0;
      while (cursor > startWindowMs) {
        const pStart = Math.max(startWindowMs, cursor - slotMs);
        const show = shows[backIdx % shows.length];
        programs.push({
          id: `epg_${ch.id}_past_${backIdx}`,
          channelId: ch.id,
          title: show.title,
          subtitle: show.subtitle,
          startMs: pStart,
          endMs: cursor,
          posterUri: `cache://poster/${ch.id}_${backIdx % 4}`,
          canArchive: isArchiveEligible(pStart, cursor),
        });
        cursor = pStart;
        backIdx += 1;
      }

      programs.push({
        id: 'epg_ch_stb_live',
        channelId: 'ch_stb',
        title: "Холостяк-15. В'ячеслав Кравцов Episode 7",
        subtitle: 'Прем’єра сезону · Випуск 7',
        startMs: liveStart,
        endMs: liveEnd,
        posterUri: 'cache://poster/stb_bachelor15',
        canArchive: true,
      });

      programs.push({
        id: 'epg_ch_stb_next',
        channelId: 'ch_stb',
        title: 'Звернення Президента',
        subtitle: 'Офіційна трансляція',
        startMs: liveEnd,
        endMs: nextEnd,
        posterUri: 'cache://poster/stb_address',
        canArchive: false,
      });

      let fwdCursor = nextEnd;
      let fwdIdx = 0;
      while (fwdCursor < endWindowMs) {
        const pEnd = Math.min(endWindowMs, fwdCursor + slotMs);
        const show = shows[(fwdIdx + 1) % shows.length];
        programs.push({
          id: `epg_${ch.id}_fwd_${fwdIdx}`,
          channelId: ch.id,
          title: show.title,
          subtitle: show.subtitle,
          startMs: fwdCursor,
          endMs: pEnd,
          posterUri: `cache://poster/${ch.id}_${fwdIdx % 4}`,
          canArchive: false,
        });
        fwdCursor = pEnd;
        fwdIdx += 1;
      }
    } else {
      const channelOffset = (ch.number % 3) * 15 * MINUTE_MS;
      const anchorSlotStart = anchorMs - 40 * MINUTE_MS - channelOffset;

      let cursor = anchorSlotStart;
      let backIdx = 0;
      while (cursor > startWindowMs) {
        const pStart = Math.max(startWindowMs, cursor - slotMs);
        const show = shows[(backIdx + 1) % shows.length];
        programs.push({
          id: `epg_${ch.id}_past_${backIdx}`,
          channelId: ch.id,
          title: show.title,
          subtitle: show.subtitle,
          startMs: pStart,
          endMs: cursor,
          posterUri: `cache://poster/${ch.id}_${backIdx % 4}`,
          canArchive: isArchiveEligible(pStart, cursor),
        });
        cursor = pStart;
        backIdx += 1;
      }

      let fwdCursor = anchorSlotStart;
      let fwdIdx = 0;
      while (fwdCursor < endWindowMs) {
        const pEnd = Math.min(endWindowMs, fwdCursor + slotMs);
        const show = shows[fwdIdx % shows.length];
        programs.push({
          id: `epg_${ch.id}_slot_${fwdIdx}`,
          channelId: ch.id,
          title: show.title,
          subtitle: show.subtitle,
          startMs: fwdCursor,
          endMs: pEnd,
          posterUri: `cache://poster/${ch.id}_${fwdIdx % 4}`,
          canArchive: isArchiveEligible(fwdCursor, pEnd),
        });
        fwdCursor = pEnd;
        fwdIdx += 1;
      }
    }
  }

  programs.sort((a, b) => a.startMs - b.startMs || a.channelId.localeCompare(b.channelId));
  return programs;
}

const VOD_ITEMS_BASE: VodCatalogItem[] = [
  {
    id: 'vod_dune2',
    kind: 'movie',
    title: 'Дюна: Частина друга',
    subtitle: '2024 · Фантастика, Драма',
    description: 'Пол Атрід об’єднується з фременами Арракіса, щоб відновити справедливість.',
    posterUri: 'cache://poster/vod_dune2',
    bannerUri: 'cache://thumb/vod_dune2_banner',
    durationMs: 166 * MINUTE_MS,
    year: 2024,
    imdb: 8.6,
    favourite: true,
  },
  {
    id: 'vod_mavka',
    kind: 'movie',
    title: 'Мавка. Лісова пісня',
    subtitle: '2023 · Анімація, Фентезі',
    description: 'Душа прадавнього Лісу закохується у талановитого музиканта Лукаша.',
    posterUri: 'cache://poster/vod_mavka',
    bannerUri: 'cache://thumb/vod_mavka_banner',
    durationMs: 99 * MINUTE_MS,
    year: 2023,
    imdb: 7.8,
  },
  {
    id: 'vod_dovbush',
    kind: 'movie',
    title: 'Довбуш',
    subtitle: '2023 · Пригоди, Історія',
    description: 'Легенда про карпатського опришка Олексу Довбуша та боротьбу за свободу.',
    posterUri: 'cache://poster/vod_dovbush',
    bannerUri: 'cache://thumb/vod_dovbush_banner',
    durationMs: 120 * MINUTE_MS,
    year: 2023,
    imdb: 8.1,
  },
  {
    id: 'vod_oppenheimer',
    kind: 'movie',
    title: 'Оппенгеймер',
    subtitle: '2023 · Драма, Біографія',
    description: 'Історія фізика Роберта Оппенгеймера та створення атомної епохи.',
    posterUri: 'cache://poster/vod_oppenheimer',
    bannerUri: 'cache://thumb/vod_oppenheimer_banner',
    durationMs: 180 * MINUTE_MS,
    year: 2023,
    imdb: 8.4,
  },
  {
    id: 'vod_pamfir',
    kind: 'movie',
    title: 'Памфір',
    subtitle: '2022 · Драма, Трилер',
    description: 'Сім’янин Леонід повертається на Буковину перед традиційним карнавалом Маланка.',
    posterUri: 'cache://poster/vod_pamfir',
    bannerUri: 'cache://thumb/vod_pamfir_banner',
    durationMs: 102 * MINUTE_MS,
    year: 2022,
    imdb: 7.9,
  },
  {
    id: 'vod_interstellar',
    kind: 'movie',
    title: 'Інтерстеллар',
    subtitle: '2014 · Фантастика, Драма',
    description: 'Експедиція крізь кротову нору у пошуках нового дому для людства.',
    posterUri: 'cache://poster/vod_interstellar',
    bannerUri: 'cache://thumb/vod_interstellar_banner',
    durationMs: 169 * MINUTE_MS,
    year: 2014,
    imdb: 8.7,
    favourite: true,
  },
  {
    id: 'vod_luksemburg',
    kind: 'movie',
    title: 'Люксембург, Люксембург',
    subtitle: '2022 · Комедія, Драма',
    description: 'Брати-близнюки з Лубен вирушають до Люксембургу у пошуках батька.',
    posterUri: 'cache://poster/vod_luksemburg',
    bannerUri: 'cache://thumb/vod_luksemburg_banner',
    durationMs: 105 * MINUTE_MS,
    year: 2022,
    imdb: 7.6,
  },
  {
    id: 'vod_inception',
    kind: 'movie',
    title: 'Початок',
    subtitle: '2010 · Фантастика, Екшн',
    description: 'Команда фахівців занурюється у багаторівневі сни для впровадження ідеї.',
    posterUri: 'cache://poster/vod_inception',
    bannerUri: 'cache://thumb/vod_inception_banner',
    durationMs: 148 * MINUTE_MS,
    year: 2010,
    imdb: 8.8,
  },
  {
    id: 'vod_kripposna',
    kind: 'series',
    title: 'Кріпосна',
    subtitle: '2019 · Драма · 2 сезони',
    description: 'Історична драма про боротьбу Катерини Вербицької за власну долю.',
    posterUri: 'cache://poster/vod_kripposna',
    bannerUri: 'cache://thumb/vod_kripposna_banner',
    durationMs: 52 * MINUTE_MS,
    year: 2019,
    imdb: 7.9,
    episodeCount: 6,
    seasons: [
      {
        number: 1,
        title: 'Сезон 1',
        episodes: [
          { id: 'ep_kr_s1e1', number: 1, title: 'Червінка', durationMs: 52 * MINUTE_MS, posterUri: 'cache://thumb/ep_kr_1' },
          { id: 'ep_kr_s1e2', number: 2, title: 'Таємний лист', durationMs: 50 * MINUTE_MS, posterUri: 'cache://thumb/ep_kr_2' },
          { id: 'ep_kr_s1e3', number: 3, title: 'Вибір серця', durationMs: 54 * MINUTE_MS, posterUri: 'cache://thumb/ep_kr_3' },
        ],
      },
      {
        number: 2,
        title: 'Сезон 2',
        episodes: [
          { id: 'ep_kr_s2e1', number: 1, title: 'Новий шлях', durationMs: 51 * MINUTE_MS, posterUri: 'cache://thumb/ep_kr_4' },
          { id: 'ep_kr_s2e2', number: 2, title: 'Київський бал', durationMs: 53 * MINUTE_MS, posterUri: 'cache://thumb/ep_kr_5' },
          { id: 'ep_kr_s2e3', number: 3, title: 'Воля', durationMs: 55 * MINUTE_MS, posterUri: 'cache://thumb/ep_kr_6' },
        ],
      },
    ],
  },
  {
    id: 'vod_spijmaty',
    kind: 'series',
    title: 'Спіймати Кайдаша',
    subtitle: '2020 · Комедія, Драма · 1 сезон',
    description: 'Сучасне прочитання класичної повісті про родину Кайдашів у Семигорах.',
    posterUri: 'cache://poster/vod_spijmaty',
    bannerUri: 'cache://thumb/vod_spijmaty_banner',
    durationMs: 48 * MINUTE_MS,
    year: 2020,
    imdb: 8.9,
    episodeCount: 4,
    favourite: true,
    seasons: [
      {
        number: 1,
        title: 'Сезон 1',
        episodes: [
          { id: 'ep_sk_s1e1', number: 1, title: 'Мотря і Карпо', durationMs: 48 * MINUTE_MS, posterUri: 'cache://thumb/ep_sk_1' },
          { id: 'ep_sk_s1e2', number: 2, title: 'Дві господині', durationMs: 47 * MINUTE_MS, posterUri: 'cache://thumb/ep_sk_2' },
          { id: 'ep_sk_s1e3', number: 3, title: 'Сімейна рада', durationMs: 49 * MINUTE_MS, posterUri: 'cache://thumb/ep_sk_3' },
          { id: 'ep_sk_s1e4', number: 4, title: 'Спецвипуск за кадром', durationMs: 45 * MINUTE_MS, posterUri: 'cache://thumb/ep_sk_4', comingSoon: true },
        ],
      },
    ],
  },
  {
    id: 'vod_chernobyl',
    kind: 'series',
    title: 'Чорнобиль',
    subtitle: '2019 · Драма, Історія · 1 сезон',
    description: 'Хроніка подій весни 1986 року та подвиг ліквідаторів.',
    posterUri: 'cache://poster/vod_chernobyl',
    bannerUri: 'cache://thumb/vod_chernobyl_banner',
    durationMs: 60 * MINUTE_MS,
    year: 2019,
    imdb: 9.3,
    episodeCount: 3,
    seasons: [
      {
        number: 1,
        title: 'Міні-серіал',
        episodes: [
          { id: 'ep_ch_s1e1', number: 1, title: '1:23:45', durationMs: 59 * MINUTE_MS, posterUri: 'cache://thumb/ep_ch_1' },
          { id: 'ep_ch_s1e2', number: 2, title: 'Будь ласка, зберігайте спокій', durationMs: 64 * MINUTE_MS, posterUri: 'cache://thumb/ep_ch_2' },
          { id: 'ep_ch_s1e3', number: 3, title: 'Відкрийся широко, земле', durationMs: 62 * MINUTE_MS, posterUri: 'cache://thumb/ep_ch_3' },
        ],
      },
    ],
  },
  {
    id: 'vod_witcher',
    kind: 'series',
    title: 'Відьмак',
    subtitle: '2019 · Фентезі, Екшн · 2 сезони',
    description: 'Геральт із Рівії шукає своє призначення у світі магії та чудовиськ.',
    posterUri: 'cache://poster/vod_witcher',
    bannerUri: 'cache://thumb/vod_witcher_banner',
    durationMs: 58 * MINUTE_MS,
    year: 2019,
    imdb: 8.0,
    episodeCount: 4,
    seasons: [
      {
        number: 1,
        title: 'Сезон 1',
        episodes: [
          { id: 'ep_wt_s1e1', number: 1, title: 'Початок кінця', durationMs: 61 * MINUTE_MS, posterUri: 'cache://thumb/ep_wt_1' },
          { id: 'ep_wt_s1e2', number: 2, title: 'Чотири марки', durationMs: 59 * MINUTE_MS, posterUri: 'cache://thumb/ep_wt_2' },
        ],
      },
      {
        number: 2,
        title: 'Сезон 2',
        episodes: [
          { id: 'ep_wt_s2e1', number: 1, title: 'Зерно істини', durationMs: 62 * MINUTE_MS, posterUri: 'cache://thumb/ep_wt_3' },
          { id: 'ep_wt_s2e2', number: 2, title: 'Каер Морхен', durationMs: 57 * MINUTE_MS, posterUri: 'cache://thumb/ep_wt_4' },
        ],
      },
    ],
  },
];

const SHOW_ITEMS_BASE: VodCatalogItem[] = [
  {
    id: 'show_bachelor',
    kind: 'show_tv',
    title: 'Холостяк-15',
    subtitle: 'СТБ · Романтичне реаліті',
    description: 'Романтичний проєкт із В’ячеславом Кравцовим у пошуках справжнього кохання.',
    posterUri: 'cache://poster/show_bachelor',
    bannerUri: 'cache://thumb/show_bachelor_banner',
    durationMs: 90 * MINUTE_MS,
    year: 2026,
    imdb: 7.4,
    episodeCount: 7,
    favourite: true,
    seasons: [
      {
        number: 15,
        title: 'Сезон 15',
        episodes: [
          { id: 'ep_bach_15_6', number: 6, title: 'Випуск 6 · Побачення в горах', durationMs: 88 * MINUTE_MS, posterUri: 'cache://thumb/ep_bach_6' },
          { id: 'ep_bach_15_7', number: 7, title: "В'ячеслав Кравцов Episode 7", durationMs: 90 * MINUTE_MS, posterUri: 'cache://thumb/ep_bach_7' },
        ],
      },
    ],
  },
  {
    id: 'show_masterchef',
    kind: 'show_tv',
    title: 'МастерШеф-14',
    subtitle: 'СТБ · Кулінарне шоу',
    description: 'Найкращі кулінари-аматори країни змагаються за звання МастерШефа.',
    posterUri: 'cache://poster/show_masterchef',
    bannerUri: 'cache://thumb/show_masterchef_banner',
    durationMs: 95 * MINUTE_MS,
    year: 2025,
    imdb: 8.1,
    episodeCount: 3,
    seasons: [
      {
        number: 14,
        title: 'Сезон 14',
        episodes: [
          { id: 'ep_mc_14_11', number: 11, title: 'Битва чорних фартухів', durationMs: 94 * MINUTE_MS, posterUri: 'cache://thumb/ep_mc_11' },
          { id: 'ep_mc_14_12', number: 12, title: 'Півфінальний сет', durationMs: 95 * MINUTE_MS, posterUri: 'cache://thumb/ep_mc_12' },
          { id: 'ep_mc_14_13', number: 13, title: 'Суперфінал сезону', durationMs: 100 * MINUTE_MS, posterUri: 'cache://thumb/ep_mc_13', comingSoon: true },
        ],
      },
    ],
  },
  {
    id: 'show_dancing',
    kind: 'show_tv',
    title: 'Танці з зірками',
    subtitle: '1+1 · Танцювальний проєкт',
    description: 'Зіркові пари виходять на головний паркет країни.',
    posterUri: 'cache://poster/show_dancing',
    bannerUri: 'cache://thumb/show_dancing_banner',
    durationMs: 110 * MINUTE_MS,
    year: 2025,
    imdb: 7.7,
    episodeCount: 2,
    seasons: [
      {
        number: 9,
        title: 'Сезон 9',
        episodes: [
          { id: 'ep_dance_9_1', number: 1, title: 'Прем’єрний ефір', durationMs: 110 * MINUTE_MS, posterUri: 'cache://thumb/ep_dance_1' },
          { id: 'ep_dance_9_2', number: 2, title: 'Вечір кінохітів', durationMs: 108 * MINUTE_MS, posterUri: 'cache://thumb/ep_dance_2' },
        ],
      },
    ],
  },
  {
    id: 'show_world_inside_out',
    kind: 'show_vod',
    title: 'Світ навиворіт',
    subtitle: 'Тревел-шоу · Архіви експедицій',
    description: 'Незвідані маршрути та унікальні традиції з усіх куточків світу.',
    posterUri: 'cache://poster/show_world_inside_out',
    bannerUri: 'cache://thumb/show_world_banner',
    durationMs: 48 * MINUTE_MS,
    year: 2024,
    imdb: 8.8,
    episodeCount: 2,
    seasons: [
      {
        number: 14,
        title: 'Еквадор',
        episodes: [
          { id: 'ep_wio_1', number: 1, title: 'Анди та вулкани', durationMs: 48 * MINUTE_MS, posterUri: 'cache://thumb/ep_wio_1' },
          { id: 'ep_wio_2', number: 2, title: 'Джунглі Амазонії', durationMs: 46 * MINUTE_MS, posterUri: 'cache://thumb/ep_wio_2' },
        ],
      },
    ],
  },
  {
    id: 'show_liga_smihu',
    kind: 'show_vod',
    title: 'Ліга Сміху',
    subtitle: 'Гумор · Волонтерський десант',
    description: 'Улюблені команди та тренери у новому благодійному сезоні.',
    posterUri: 'cache://poster/show_liga_smihu',
    bannerUri: 'cache://thumb/show_liga_banner',
    durationMs: 75 * MINUTE_MS,
    year: 2025,
    imdb: 7.9,
    episodeCount: 2,
    seasons: [
      {
        number: 10,
        title: 'Сезон 10',
        episodes: [
          { id: 'ep_ls_1', number: 1, title: 'Фестиваль в Одесі', durationMs: 75 * MINUTE_MS, posterUri: 'cache://thumb/ep_ls_1' },
          { id: 'ep_ls_2', number: 2, title: 'Кубок столиці', durationMs: 72 * MINUTE_MS, posterUri: 'cache://thumb/ep_ls_2' },
        ],
      },
    ],
  },
  {
    id: 'show_levy',
    kind: 'show_vod',
    title: 'Леви на джипі',
    subtitle: 'Імпровізація · Вибрані випуски',
    description: 'Комедійна імпровізація, скетчі та зіркові гості.',
    posterUri: 'cache://poster/show_levy',
    bannerUri: 'cache://thumb/show_levy_banner',
    durationMs: 42 * MINUTE_MS,
    year: 2025,
    imdb: 8.2,
    episodeCount: 2,
    seasons: [
      {
        number: 1,
        title: 'Найкраще',
        episodes: [
          { id: 'ep_levy_1', number: 1, title: 'Джип-тур: Карпати', durationMs: 42 * MINUTE_MS, posterUri: 'cache://thumb/ep_levy_1' },
          { id: 'ep_levy_2', number: 2, title: 'Стендап-вечір', durationMs: 44 * MINUTE_MS, posterUri: 'cache://thumb/ep_levy_2' },
        ],
      },
    ],
  },
];

function createDemoYouTubeItems(anchorMs: number): {
  items: VodCatalogItem[];
  folderChildren: Record<string, VodCatalogItem[]>;
  sectionIds: Record<string, string[]>;
} {
  const items: VodCatalogItem[] = [
    {
      id: 'yt_ukrainian_jazz',
      kind: 'youtube_video',
      title: 'Kyiv Evening Lo-Fi & Jazz Radio',
      subtitle: 'Live stream · 1080p',
      description: 'Цілодобова добірка вечірнього джазу та lo-fi бітів для фону.',
      posterUri: 'cache://thumb/yt_ukrainian_jazz',
      channelTitle: 'Radio Kyiv',
      publishedMs: anchorMs - 3 * HOUR_MS,
      viewCount: 18_400,
      isLive: true,
    },
    {
      id: 'yt_carpathians_4k',
      kind: 'youtube_video',
      title: 'Карпати з висоти пташиного польоту · Осіння Чорногора',
      subtitle: '24 хв · Документальний фільм',
      description: 'Подорож Чорногірським хребтом від Говерли до Піп Івана.',
      posterUri: 'cache://thumb/yt_carpathians_4k',
      durationMs: 24 * MINUTE_MS,
      channelTitle: 'Ukraїner',
      publishedMs: anchorMs - 14 * HOUR_MS,
      viewCount: 412_000,
      favourite: true,
    },
    {
      id: 'yt_pi_diy_tv',
      kind: 'youtube_video',
      title: 'Raspberry Pi 3B+ 60 FPS TV UI — Огляд архітектури',
      subtitle: '18 хв · Технології',
      description: 'Як змусити QuickJS + OpenGL ES малювати інтерфейс на 1 ГБ RAM.',
      posterUri: 'cache://thumb/yt_pi_diy_tv',
      durationMs: 18 * MINUTE_MS,
      channelTitle: 'Embedded UA',
      publishedMs: anchorMs - 2 * DAY_MS,
      viewCount: 63_200,
    },
    {
      id: 'yt_borscht_recipe',
      kind: 'youtube_video',
      title: 'Автентичний український борщ у печі з пампушками',
      subtitle: '15 хв · Кулінарія',
      description: 'Покроковий рецепт від шеф-кухаря Євгена Клопотенка.',
      posterUri: 'cache://thumb/yt_borscht_recipe',
      durationMs: 15 * MINUTE_MS,
      channelTitle: 'Смачно вдома',
      publishedMs: anchorMs - 3 * DAY_MS,
      viewCount: 890_000,
    },
    {
      id: 'yt_space_webb',
      kind: 'youtube_video',
      title: 'Нові знімки телескопа Джеймс Вебб: що знайшли у 2026',
      subtitle: '31 хв · Наука',
      description: 'Розбір останніх відкриттів екзопланет та далеких галактик.',
      posterUri: 'cache://thumb/yt_space_webb',
      durationMs: 31 * MINUTE_MS,
      channelTitle: 'Всесвіт UA',
      publishedMs: anchorMs - 4 * DAY_MS,
      viewCount: 245_000,
    },
    {
      id: 'yt_acoustic_session',
      kind: 'youtube_video',
      title: 'Акустичний лайв на терасі у Львові',
      subtitle: '42 хв · Музика',
      description: 'Камерний вечірній концерт українського інді-гурту.',
      posterUri: 'cache://thumb/yt_acoustic_session',
      durationMs: 42 * MINUTE_MS,
      channelTitle: 'Lviv Sessions',
      publishedMs: anchorMs - 5 * DAY_MS,
      viewCount: 129_000,
    },
    {
      id: 'yt_f1_highlights',
      kind: 'youtube_video',
      title: 'Гран-прі Австралії: найкращі обгони та тактика піт-стопів',
      subtitle: '12 хв · Автоспорт',
      description: 'Огляд ключових моментів перегонів та аналіз телеметрії.',
      posterUri: 'cache://thumb/yt_f1_highlights',
      durationMs: 12 * MINUTE_MS,
      channelTitle: 'Motorsport Studio',
      publishedMs: anchorMs - 1 * DAY_MS,
      viewCount: 530_000,
    },
    {
      id: 'yt_kyiv_history',
      kind: 'youtube_video',
      title: 'Золоті Ворота і старий Поділ: історія київських кварталів',
      subtitle: '27 хв · Історія',
      description: 'Архівні фото та маловідомі легенди столиці.',
      posterUri: 'cache://thumb/yt_kyiv_history',
      durationMs: 27 * MINUTE_MS,
      channelTitle: 'Історія поруч',
      publishedMs: anchorMs - 6 * DAY_MS,
      viewCount: 178_000,
    },
    {
      id: 'yt_pl_documentary',
      kind: 'youtube_playlist',
      title: 'Документальні фільми про Україну',
      subtitle: 'Плейлист · 4 відео',
      description: 'Зібрані випуски про міста, гори, ремесла та людей.',
      posterUri: 'cache://thumb/yt_pl_documentary',
      channelTitle: 'Ukraїner',
      publishedMs: anchorMs - 2 * DAY_MS,
      episodeCount: 4,
    },
    {
      id: 'yt_pl_tech_talks',
      kind: 'youtube_playlist',
      title: 'Embedded & Rust для Smart TV',
      subtitle: 'Плейлист · 3 відео',
      description: 'Лекції про QuickJS, Taffy Flexbox та низькорівневий рендеринг.',
      posterUri: 'cache://thumb/yt_pl_tech_talks',
      channelTitle: 'Embedded UA',
      publishedMs: anchorMs - 3 * DAY_MS,
      episodeCount: 3,
    },
    {
      id: 'yt_ch_ukrainer',
      kind: 'youtube_channel',
      title: 'Ukraїner',
      subtitle: 'Канал · 1.2M підписників',
      description: 'Медіапроєкт, що досліджує регіони, культуру та спадщину.',
      posterUri: 'cache://thumb/yt_ch_ukrainer',
      channelTitle: 'Ukraїner',
      episodeCount: 3,
    },
    {
      id: 'yt_ch_vsesvit',
      kind: 'youtube_channel',
      title: 'Всесвіт UA',
      subtitle: 'Канал · 480K підписників',
      description: 'Космос, фізика та технології майбутнього зрозумілою мовою.',
      posterUri: 'cache://thumb/yt_ch_vsesvit',
      channelTitle: 'Всесвіт UA',
      episodeCount: 2,
    },
  ];

  const byId = new Map(items.map((item) => [item.id, item]));

  const folderChildren: Record<string, VodCatalogItem[]> = {
    yt_pl_documentary: [
      byId.get('yt_carpathians_4k')!,
      byId.get('yt_kyiv_history')!,
      byId.get('yt_borscht_recipe')!,
      byId.get('yt_acoustic_session')!,
    ],
    yt_pl_tech_talks: [
      byId.get('yt_pi_diy_tv')!,
      byId.get('yt_space_webb')!,
      byId.get('yt_f1_highlights')!,
    ],
    yt_ch_ukrainer: [
      byId.get('yt_carpathians_4k')!,
      byId.get('yt_kyiv_history')!,
      byId.get('yt_acoustic_session')!,
    ],
    yt_ch_vsesvit: [
      byId.get('yt_space_webb')!,
      byId.get('yt_pi_diy_tv')!,
    ],
  };

  const sectionIds: Record<string, string[]> = {
    recommendations: [
      'yt_carpathians_4k',
      'yt_ukrainian_jazz',
      'yt_pi_diy_tv',
      'yt_borscht_recipe',
      'yt_space_webb',
      'yt_f1_highlights',
      'yt_pl_documentary',
      'yt_ch_ukrainer',
    ],
    subscriptions: [
      'yt_carpathians_4k',
      'yt_space_webb',
      'yt_pi_diy_tv',
      'yt_kyiv_history',
      'yt_ch_ukrainer',
      'yt_ch_vsesvit',
    ],
    watch_later: [
      'yt_space_webb',
      'yt_kyiv_history',
      'yt_acoustic_session',
      'yt_pi_diy_tv',
    ],
    history: [
      'yt_carpathians_4k',
      'yt_borscht_recipe',
      'yt_f1_highlights',
    ],
    playlists: ['yt_pl_documentary', 'yt_pl_tech_talks'],
    trending: [
      'yt_f1_highlights',
      'yt_borscht_recipe',
      'yt_carpathians_4k',
      'yt_ukrainian_jazz',
      'yt_space_webb',
      'yt_acoustic_session',
    ],
  };

  return { items, folderChildren, sectionIds };
}

const ITEM_GENRES: Record<string, string[]> = {
  vod_dune2: ['scifi', 'drama'],
  vod_mavka: ['animation', 'family'],
  vod_dovbush: ['action', 'history'],
  vod_oppenheimer: ['drama', 'history'],
  vod_pamfir: ['drama', 'crime'],
  vod_interstellar: ['scifi', 'drama'],
  vod_luksemburg: ['comedy', 'drama'],
  vod_inception: ['scifi', 'action'],
  vod_kripposna: ['drama', 'history'],
  vod_spijmaty: ['comedy', 'drama'],
  vod_chernobyl: ['drama', 'history'],
  vod_witcher: ['fantasy', 'action'],
  show_bachelor: ['reality'],
  show_masterchef: ['reality', 'cooking'],
  show_dancing: ['reality', 'music'],
  show_world_inside_out: ['travel', 'documentary'],
  show_liga_smihu: ['comedy'],
  show_levy: ['comedy'],
};

const ITEM_POPULARITY: Record<string, number> = {
  vod_dune2: 99,
  vod_spijmaty: 97,
  vod_chernobyl: 96,
  vod_interstellar: 95,
  vod_dovbush: 93,
  vod_oppenheimer: 92,
  vod_inception: 91,
  vod_mavka: 89,
  vod_witcher: 88,
  vod_kripposna: 86,
  vod_pamfir: 84,
  vod_luksemburg: 83,
  show_bachelor: 98,
  show_masterchef: 94,
  show_world_inside_out: 92,
  show_dancing: 87,
  show_liga_smihu: 85,
  show_levy: 82,
};

const GENRE_LABELS: Record<LocaleCode, CatalogMetaOption[]> = {
  ru: [
    { id: 'all', label: 'Все' },
    { id: 'drama', label: 'Драма' },
    { id: 'comedy', label: 'Комедия' },
    { id: 'scifi', label: 'Фантастика' },
    { id: 'action', label: 'Боевик' },
    { id: 'history', label: 'История' },
    { id: 'reality', label: 'Шоу' },
  ],
  uk: [
    { id: 'all', label: 'Усі' },
    { id: 'drama', label: 'Драма' },
    { id: 'comedy', label: 'Комедія' },
    { id: 'scifi', label: 'Фантастика' },
    { id: 'action', label: 'Екшн' },
    { id: 'history', label: 'Історія' },
    { id: 'reality', label: 'Шоу' },
  ],
  en: [
    { id: 'all', label: 'All' },
    { id: 'drama', label: 'Drama' },
    { id: 'comedy', label: 'Comedy' },
    { id: 'scifi', label: 'Sci-Fi' },
    { id: 'action', label: 'Action' },
    { id: 'history', label: 'History' },
    { id: 'reality', label: 'Shows' },
  ],
};

const SORT_LABELS: Record<LocaleCode, CatalogMetaOption[]> = {
  ru: [
    { id: 'popular', label: 'Популярные' },
    { id: 'imdb', label: 'Рейтинг IMDb' },
    { id: 'newest', label: 'Новинки' },
    { id: 'alpha', label: 'А-Я' },
  ],
  uk: [
    { id: 'popular', label: 'Популярні' },
    { id: 'imdb', label: 'Рейтинг IMDb' },
    { id: 'newest', label: 'Новинки' },
    { id: 'alpha', label: 'А-Я' },
  ],
  en: [
    { id: 'popular', label: 'Popular' },
    { id: 'imdb', label: 'IMDb Rating' },
    { id: 'newest', label: 'Newest' },
    { id: 'alpha', label: 'A-Z' },
  ],
};

/**
 * 9-tab SWEET.TV channel taxonomy matching `mediastick_sweetchannels.py`.
 */
const CHANNEL_TAB_LABELS: Record<LocaleCode, CatalogMetaOption[]> = {
  ru: [
    { id: 'main', label: 'Основные' },
    { id: 'g:cinema', label: 'Кино и сериалы' },
    { id: 'g:knowledge', label: 'Познавательные' },
    { id: 'g:kids', label: 'Детские' },
    { id: 'g:sport', label: 'Спорт' },
    { id: 'g:news', label: 'Новости' },
    { id: 'g:music', label: 'Музыка' },
    { id: 'fast', label: '24/7' },
    { id: 'all', label: 'Все' },
  ],
  uk: [
    { id: 'main', label: 'Основні' },
    { id: 'g:cinema', label: 'Кіно та серіали' },
    { id: 'g:knowledge', label: 'Пізнавальні' },
    { id: 'g:kids', label: 'Дитячі' },
    { id: 'g:sport', label: 'Спорт' },
    { id: 'g:news', label: 'Новини' },
    { id: 'g:music', label: 'Музика' },
    { id: 'fast', label: '24/7' },
    { id: 'all', label: 'Усі' },
  ],
  en: [
    { id: 'main', label: 'Main' },
    { id: 'g:cinema', label: 'Movies & Series' },
    { id: 'g:knowledge', label: 'Knowledge' },
    { id: 'g:kids', label: 'Kids' },
    { id: 'g:sport', label: 'Sport' },
    { id: 'g:news', label: 'News' },
    { id: 'g:music', label: 'Music' },
    { id: 'fast', label: '24/7' },
    { id: 'all', label: 'All' },
  ],
};

const YT_KIND_LABELS: Record<LocaleCode, CatalogMetaOption[]> = {
  ru: [
    { id: 'all', label: 'Все' },
    { id: 'video', label: 'Видео' },
    { id: 'playlist', label: 'Плейлисты' },
    { id: 'channel', label: 'Каналы' },
    { id: 'live', label: 'Эфир' },
  ],
  uk: [
    { id: 'all', label: 'Усі' },
    { id: 'video', label: 'Відео' },
    { id: 'playlist', label: 'Плейлисти' },
    { id: 'channel', label: 'Канали' },
    { id: 'live', label: 'Ефір' },
  ],
  en: [
    { id: 'all', label: 'All' },
    { id: 'video', label: 'Video' },
    { id: 'playlist', label: 'Playlists' },
    { id: 'channel', label: 'Channels' },
    { id: 'live', label: 'Live' },
  ],
};

export function getCatalogMeta(
  source: 'sweettv' | 'youtube',
  sectionOrLocale: string | LocaleCode = 'channels',
  maybeLocale?: LocaleCode
): {
  genres: CatalogMetaOption[];
  sortModes: CatalogMetaOption[];
  categories: CatalogMetaOption[];
} {
  let section = 'channels';
  let requestedLocale: LocaleCode = 'ru';
  if (maybeLocale !== undefined) {
    section = sectionOrLocale;
    requestedLocale = maybeLocale;
  } else if (
    sectionOrLocale === 'ru' ||
    sectionOrLocale === 'uk' ||
    sectionOrLocale === 'en'
  ) {
    requestedLocale = sectionOrLocale;
  } else {
    section = sectionOrLocale;
  }

  const lang = requestedLocale in GENRE_LABELS ? requestedLocale : 'ru';
  if (source === 'youtube') {
    return {
      genres: YT_KIND_LABELS[lang].map((o) => ({ ...o })),
      sortModes: SORT_LABELS[lang]
        .filter((o) => o.id !== 'imdb')
        .map((o) => ({ ...o })),
      categories: YT_KIND_LABELS[lang].map((o) => ({ ...o })),
    };
  }
  const genres =
    section === 'shows'
      ? GENRE_LABELS[lang].filter(
          (o) => o.id === 'all' || o.id === 'reality' || o.id === 'comedy'
        )
      : GENRE_LABELS[lang];
  return {
    genres: genres.map((o) => ({ ...o })),
    sortModes: SORT_LABELS[lang].map((o) => ({ ...o })),
    categories: CHANNEL_TAB_LABELS[lang].map((o) => ({ ...o })),
  };
}

/**
 * Shared Next Up resolver (matching `mediastick_sweetapi.resolve_next_up` #56/#89):
 * 1. Most recently updated unfinished playable episode -> 'resume'
 * 2. Next unwatched playable episode after most recently watched -> 'next'
 * 3. First playable episode -> 'start'
 */
export function resolveNextUpEpisode(
  item: VodCatalogItem,
  resumePositions: SystemStateSnapshot['resumePositions']
): NextUpResolution | null {
  if (!item.seasons || item.seasons.length === 0) {
    return null;
  }

  type Entry = {
    seasonIdx: number;
    episodeIdx: number;
    seasonNumber: number;
    episode: NonNullable<VodCatalogItem['seasons']>[number]['episodes'][number];
    pos: number;
    watched: boolean;
    updatedAtMs: number;
  };

  const playableEntries: Entry[] = [];
  item.seasons.forEach((season, si) => {
    season.episodes.forEach((ep, ei) => {
      if (ep.comingSoon) return;
      const resumeKey = `vod:${item.id}:${ep.id}`;
      const rec = resumePositions[resumeKey];
      const pos = rec ? Math.max(0, rec.positionMs) : 0;
      const dur = rec?.durationMs || ep.durationMs;
      const watched = dur > 0 && pos >= Math.max(1, dur - 30_000);
      playableEntries.push({
        seasonIdx: si,
        episodeIdx: ei,
        seasonNumber: season.number,
        episode: ep,
        pos: watched ? 0 : pos,
        watched,
        updatedAtMs: rec?.updatedAtMs ?? 0,
      });
    });
  });

  if (playableEntries.length === 0) {
    return null;
  }

  const unfinished = playableEntries.filter((e) => e.pos > 0 && !e.watched);
  if (unfinished.length > 0) {
    unfinished.sort(
      (a, b) =>
        b.updatedAtMs - a.updatedAtMs ||
        b.seasonIdx - a.seasonIdx ||
        b.episodeIdx - a.episodeIdx
    );
    const chosen = unfinished[0];
    return {
      seasonNumber: chosen.seasonNumber,
      episode: chosen.episode,
      resumePositionMs: chosen.pos,
      mode: 'resume',
    };
  }

  const watched = playableEntries.filter((e) => e.watched);
  if (watched.length > 0) {
    watched.sort(
      (a, b) =>
        b.updatedAtMs - a.updatedAtMs ||
        b.seasonIdx - a.seasonIdx ||
        b.episodeIdx - a.episodeIdx
    );
    const lastWatched = watched[0];
    const lastFlatIdx = playableEntries.indexOf(lastWatched);
    for (let i = lastFlatIdx + 1; i < playableEntries.length; i += 1) {
      if (!playableEntries[i].watched) {
        return {
          seasonNumber: playableEntries[i].seasonNumber,
          episode: playableEntries[i].episode,
          resumePositionMs: 0,
          mode: 'next',
        };
      }
    }
    return {
      seasonNumber: lastWatched.seasonNumber,
      episode: lastWatched.episode,
      resumePositionMs: 0,
      mode: 'start',
    };
  }

  const first = playableEntries[0];
  return {
    seasonNumber: first.seasonNumber,
    episode: first.episode,
    resumePositionMs: 0,
    mode: 'start',
  };
}

const ONBOARDING_COPY: Record<
  LocaleCode,
  {
    keys: {
      kicker: { tv: string; phone: string };
      title: { tv: string; phone: string };
      steps: OnboardingDoc['steps'];
      hint: { tv: string; phone: string };
      chips: string[];
      items: Array<{ id: string; label: string }>;
    };
    sweettvSignin: {
      kicker: { tv: string; phone: string };
      title: { tv: string; phone: string };
      steps: OnboardingDoc['steps'];
      hint: { tv: string; phone: string };
      chips: string[];
    };
    youtubeSignin: {
      kicker: { tv: string; phone: string };
      title: { tv: string; phone: string };
      steps: OnboardingDoc['steps'];
      hint: { tv: string; phone: string };
      chips: string[];
    };
  }
> = {
  ru: {
    keys: {
      kicker: { tv: 'Настройка YouTube', phone: 'Мастер ключа Google' },
      title: {
        tv: 'Настройка ключа Google API',
        phone: 'Мастер ключа Google (4 шага)',
      },
      steps: [
        { id: 'project', tv: '1. Создайте проект Google Cloud', phone: 'Создайте проект Google Cloud' },
        { id: 'api', tv: '2. Включите YouTube Data API v3', phone: 'Включите YouTube Data API v3' },
        { id: 'oauth', tv: '3. Создайте TV OAuth и API Key', phone: 'Создайте TV OAuth и API Key' },
        { id: 'save', tv: '4. Введите ключи на телефоне', phone: 'Проверьте ключи на телефоне' },
      ],
      hint: {
        tv: 'Секреты проверяются на телефоне',
        phone: 'Секреты не отправляются на ТВ',
      },
      chips: ['1. Проект', '2. API', '3. OAuth', '4. Проверка'],
      items: [
        { id: 'project', label: 'Проект Google Cloud создан' },
        { id: 'api', label: 'YouTube Data API v3 включён' },
        { id: 'oauth', label: 'Клиент TV OAuth настроен' },
        { id: 'save', label: 'Локальная проверка пройдена' },
      ],
    },
    sweettvSignin: {
      kicker: { tv: 'SWEET.TV', phone: 'Активация SWEET.TV' },
      title: {
        tv: 'Вход в SWEET.TV',
        phone: 'Подключите SWEET.TV на ТВ',
      },
      steps: [
        { id: 'open', tv: '1. Откройте sweet.tv/activate', phone: 'Откройте sweet.tv/activate' },
        { id: 'code', tv: '2. Введите код с экрана ТВ', phone: 'Введите код активации' },
        { id: 'confirm', tv: '3. Подтвердите устройство', phone: 'Подтвердите Media Stick' },
      ],
      hint: {
        tv: 'Код действует 10 минут',
        phone: 'Скопируйте код или откройте ссылку',
      },
      chips: ['1. Ссылка', '2. Код', '3. Готово'],
    },
    youtubeSignin: {
      kicker: { tv: 'YouTube', phone: 'Вход в аккаунт Google' },
      title: {
        tv: 'Вход в YouTube',
        phone: 'Подключите аккаунт YouTube',
      },
      steps: [
        { id: 'open', tv: '1. Откройте google.com/device', phone: 'Откройте google.com/device' },
        { id: 'code', tv: '2. Введите код активации', phone: 'Введите код устройства' },
        { id: 'allow', tv: '3. Выберите канал YouTube', phone: 'Выберите профиль и разрешите' },
      ],
      hint: {
        tv: 'Не вводите пароль на экране ТВ',
        phone: 'Завершите вход в браузере',
      },
      chips: ['1. Ссылка', '2. Код', '3. Доступ'],
    },
  },
  uk: {
    keys: {
      kicker: { tv: 'Налаштування YouTube', phone: 'Майстер ключа Google' },
      title: {
        tv: 'Налаштування ключа Google API',
        phone: 'Майстер ключа Google (4 кроки)',
      },
      steps: [
        { id: 'project', tv: '1. Створіть проєкт Google Cloud', phone: 'Створіть проєкт Google Cloud' },
        { id: 'api', tv: '2. Увімкніть YouTube Data API v3', phone: 'Увімкніть YouTube Data API v3' },
        { id: 'oauth', tv: '3. Створіть TV OAuth і API Key', phone: 'Створіть TV OAuth і API Key' },
        { id: 'save', tv: '4. Введіть ключі на телефоні', phone: 'Перевірте ключі на телефоні' },
      ],
      hint: {
        tv: 'Секрети перевіряються на телефоні',
        phone: 'Секрети не надсилаються на ТБ',
      },
      chips: ['1. Проєкт', '2. API', '3. OAuth', '4. Перевірка'],
      items: [
        { id: 'project', label: 'Проєкт Google Cloud створено' },
        { id: 'api', label: 'YouTube Data API v3 увімкнено' },
        { id: 'oauth', label: 'Клієнт TV OAuth налаштовано' },
        { id: 'save', label: 'Локальну перевірку пройдено' },
      ],
    },
    sweettvSignin: {
      kicker: { tv: 'SWEET.TV', phone: 'Активація SWEET.TV' },
      title: {
        tv: 'Вхід у SWEET.TV',
        phone: 'Підключіть SWEET.TV на ТБ',
      },
      steps: [
        { id: 'open', tv: '1. Відкрийте sweet.tv/activate', phone: 'Відкрийте sweet.tv/activate' },
        { id: 'code', tv: '2. Введіть код з екрана ТБ', phone: 'Введіть код активації' },
        { id: 'confirm', tv: '3. Підтвердіть пристрій', phone: 'Підтвердіть Media Stick' },
      ],
      hint: {
        tv: 'Код дійсний 10 хвилин',
        phone: 'Скопіюйте код або відкрийте лінк',
      },
      chips: ['1. Посилання', '2. Код', '3. Готово'],
    },
    youtubeSignin: {
      kicker: { tv: 'YouTube', phone: 'Вхід в акаунт Google' },
      title: {
        tv: 'Вхід у YouTube',
        phone: 'Підключіть акаунт YouTube',
      },
      steps: [
        { id: 'open', tv: '1. Відкрийте google.com/device', phone: 'Відкрийте google.com/device' },
        { id: 'code', tv: '2. Введіть код активації', phone: 'Введіть код пристрою' },
        { id: 'allow', tv: '3. Оберіть канал YouTube', phone: 'Оберіть профіль і дозвольте' },
      ],
      hint: {
        tv: 'Не вводьте пароль на екрані ТБ',
        phone: 'Завершіть вхід у браузері',
      },
      chips: ['1. Посилання', '2. Код', '3. Доступ'],
    },
  },
  en: {
    keys: {
      kicker: { tv: 'YouTube Setup', phone: 'Google Key Wizard' },
      title: {
        tv: 'Google API Key Setup',
        phone: '4-step Google Key Wizard',
      },
      steps: [
        { id: 'project', tv: '1. Create Google Cloud project', phone: 'Create Google Cloud project' },
        { id: 'api', tv: '2. Enable YouTube Data API v3', phone: 'Enable YouTube Data API v3' },
        { id: 'oauth', tv: '3. Create TV OAuth & API Key', phone: 'Create TV OAuth & API Key' },
        { id: 'save', tv: '4. Enter keys on your phone', phone: 'Validate locally on phone' },
      ],
      hint: {
        tv: 'Secrets stay on your phone',
        phone: 'Keys never leave this device',
      },
      chips: ['1. Project', '2. API', '3. OAuth', '4. Verify'],
      items: [
        { id: 'project', label: 'Google Cloud project created' },
        { id: 'api', label: 'YouTube Data API v3 enabled' },
        { id: 'oauth', label: 'TV OAuth client configured' },
        { id: 'save', label: 'Local key check complete' },
      ],
    },
    sweettvSignin: {
      kicker: { tv: 'SWEET.TV', phone: 'SWEET.TV Activation' },
      title: {
        tv: 'Sign in to SWEET.TV',
        phone: 'Activate SWEET.TV on TV',
      },
      steps: [
        { id: 'open', tv: '1. Open sweet.tv/activate', phone: 'Open sweet.tv/activate' },
        { id: 'code', tv: '2. Enter the code from TV', phone: 'Enter activation code' },
        { id: 'confirm', tv: '3. Confirm this device', phone: 'Confirm Media Stick' },
      ],
      hint: {
        tv: 'Code valid for 10 minutes',
        phone: 'Copy code or open activation link',
      },
      chips: ['1. Open', '2. Code', '3. Done'],
    },
    youtubeSignin: {
      kicker: { tv: 'YouTube', phone: 'Google Device Sign-in' },
      title: {
        tv: 'Sign in to YouTube',
        phone: 'Connect YouTube account',
      },
      steps: [
        { id: 'open', tv: '1. Open google.com/device', phone: 'Open google.com/device' },
        { id: 'code', tv: '2. Enter activation code', phone: 'Enter device code' },
        { id: 'allow', tv: '3. Select YouTube channel', phone: 'Select profile and allow' },
      ],
      hint: {
        tv: 'Do not enter passwords on TV',
        phone: 'Complete sign-in in browser',
      },
      chips: ['1. Link', '2. Code', '3. Allow'],
    },
  },
};

export function createDemoOnboardingDoc(
  service: 'youtube' | 'sweettv',
  flow: 'signin' | 'keys',
  nowMs: number,
  langOrRound: LocaleCode | number = 'ru',
  maybeExtra?: number | LocaleCode
): OnboardingDoc {
  let lang: LocaleCode = 'ru';
  let round = 1;
  if (typeof langOrRound === 'string') {
    lang = langOrRound in ONBOARDING_COPY ? langOrRound : 'ru';
    if (typeof maybeExtra === 'number') round = maybeExtra;
  } else {
    round = langOrRound;
    if (typeof maybeExtra === 'string' && maybeExtra in ONBOARDING_COPY) {
      lang = maybeExtra;
    }
  }

  const copy = ONBOARDING_COPY[lang] ?? ONBOARDING_COPY.ru;
  const expiresMs = nowMs + 600_000;

  if (flow === 'keys') {
    const c = copy.keys;
    return {
      v: 1,
      service: 'youtube',
      flow: 'keys',
      state: 'active',
      kicker: { ...c.kicker },
      title: { ...c.title },
      step: 0,
      steps: c.steps.map((s) => ({ ...s })),
      hint: { ...c.hint },
      chips: [
        c.chips.map((t, idx) => ({
          t,
          s: idx === 0 ? ('now' as const) : ('todo' as const),
        })),
      ],
      items: c.items.map((item) => ({ ...item, s: 'wait' as const })),
      round,
      rounds: 4,
      expiresMs,
    };
  }

  if (service === 'sweettv') {
    const c = copy.sweettvSignin;
    const suffix = String(4200 + ((round * 137) % 5000)).padStart(4, '0');
    return {
      v: 1,
      service: 'sweettv',
      flow: 'signin',
      state: 'active',
      kicker: { ...c.kicker },
      title: { ...c.title },
      step: 0,
      steps: c.steps.map((s) => ({ ...s })),
      code: `STV-${suffix}`,
      link: 'https://sweet.tv/activate',
      hint: { ...c.hint },
      chips: [
        c.chips.map((t, idx) => ({
          t,
          s: idx === 0 ? ('now' as const) : ('todo' as const),
        })),
      ],
      round,
      rounds: 3,
      expiresMs,
    };
  }

  const c = copy.youtubeSignin;
  const ytDigits = String(1000 + ((round * 271) % 8999)).padStart(4, '0');
  return {
    v: 1,
    service: 'youtube',
    flow: 'signin',
    state: 'active',
    kicker: { ...c.kicker },
    title: { ...c.title },
    step: 0,
    steps: c.steps.map((s) => ({ ...s })),
    code: `ABCD-${ytDigits}`,
    link: 'https://google.com/device',
    hint: { ...c.hint },
    chips: [
      c.chips.map((t, idx) => ({
        t,
        s: idx === 0 ? ('now' as const) : ('todo' as const),
      })),
    ],
    round,
    rounds: 3,
    expiresMs,
  };
}

export function createDemoDataset(
  anchorMs = DEFAULT_DEMO_ANCHOR_MS,
  initialLang: LocaleCode = 'ru'
): DemoDataset {
  const initialFavourites = new Set<string>([
    'ch:ch_stb',
    'ch:ch_1plus1',
    'ch:ch_novyi',
    'vod:vod_dune2',
    'vod:vod_interstellar',
    'vod:vod_spijmaty',
    'show:show_bachelor',
    'yt:yt_carpathians_4k',
  ]);

  const channels = createDemoChannels(initialFavourites);
  const epgPrograms = createDemoEpg(channels, anchorMs);
  const vodItems = VOD_ITEMS_BASE.map((item) => ({
    ...item,
    favourite: initialFavourites.has(`vod:${item.id}`),
    seasons: item.seasons?.map((s) => ({
      ...s,
      episodes: s.episodes.map((ep) => ({ ...ep })),
    })),
  }));
  const showItems = SHOW_ITEMS_BASE.map((item) => ({
    ...item,
    favourite: initialFavourites.has(`show:${item.id}`),
    seasons: item.seasons?.map((s) => ({
      ...s,
      episodes: s.episodes.map((ep) => ({ ...ep })),
    })),
  }));

  const yt = createDemoYouTubeItems(anchorMs);
  const youtubeItems = yt.items.map((item) => ({
    ...item,
    favourite: initialFavourites.has(`yt:${item.id}`),
  }));

  const quickResumeCapsules: QuickResumeCapsule[] = [
    {
      appId: 'sweettv',
      section: 'channels',
      filter: 'main',
      focusKey: 'ch:ch_stb',
      scrollIndex: 0,
      navStack: [{ key: 'channels', title: 'TV Channels' }],
      mediaRef: {
        kind: 'channel',
        id: 'ch_stb',
        positionMs: anchorMs,
      },
      snapshotUri: 'cache://poster/stb_bachelor15',
      updatedAtMs: anchorMs - 120_000,
    },
    {
      appId: 'youtube',
      section: 'recommendations',
      filter: 'all',
      focusKey: 'yt:yt_carpathians_4k',
      scrollIndex: 1,
      navStack: [{ key: 'recommendations', title: 'Home' }],
      mediaRef: {
        kind: 'youtube',
        id: 'yt_carpathians_4k',
        positionMs: 420_000,
      },
      snapshotUri: 'cache://thumb/yt_carpathians_4k',
      updatedAtMs: anchorMs - 600_000,
    },
  ];

  const system: SystemStateSnapshot = {
    lang: initialLang,
    audioOut: 'hdmi',
    cecState: 'on',
    qualityCap: '1080p',
    favourites: Array.from(initialFavourites),
    resumePositions: {
      'vod:vod_dune2': {
        positionMs: 38 * MINUTE_MS,
        durationMs: 166 * MINUTE_MS,
        updatedAtMs: anchorMs - 1_800_000,
      },
      'vod:vod_spijmaty:ep_sk_s1e2': {
        positionMs: 14 * MINUTE_MS,
        durationMs: 47 * MINUTE_MS,
        updatedAtMs: anchorMs - 3_600_000,
      },
      'youtube:yt_carpathians_4k': {
        positionMs: 7 * MINUTE_MS,
        durationMs: 24 * MINUTE_MS,
        updatedAtMs: anchorMs - 600_000,
      },
    },
    ytKeysConfigured: true,
    ytSignedIn: true,
    ytProfiles: [
      { id: 'yt_main', name: 'Alex', avatarColor: '#00D2C6' },
      { id: 'yt_family', name: 'Family', avatarColor: '#FFC857' },
    ],
    activeYtProfileId: 'yt_main',
    ytHasChannel: 'yes',
    sweettvSignedIn: true,
    deviceIp: '192.168.2.2',
    networkKind: 'wifi',
  };

  const cast: CastStateSnapshot = {
    owner: 'shell',
    sinceMs: anchorMs,
  };

  return {
    anchorMs,
    channels,
    epgPrograms,
    vodItems,
    showItems,
    youtubeItems,
    ytFolderChildren: yt.folderChildren,
    ytSectionIds: yt.sectionIds,
    itemGenres: { ...ITEM_GENRES },
    itemPopularity: { ...ITEM_POPULARITY },
    quickResumeCapsules,
    system,
    cast,
    onboardingDocs: [],
  };
}
