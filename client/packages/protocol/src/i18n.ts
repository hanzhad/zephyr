import type { LocaleCode } from './types.js';

export const DEFAULT_LOCALE: LocaleCode = 'ru';
export const SUPPORTED_LOCALES: readonly LocaleCode[] = ['ru', 'uk', 'en'];

const BASE_EN = {
  // common.*
  'common.appName': 'Media Stick',
  'common.ok': 'OK',
  'common.back': 'Back',
  'common.close': 'Close',
  'common.cancel': 'Cancel',
  'common.retry': 'Retry',
  'common.search': 'Search',
  'common.loading': 'Loading…',
  'common.all': 'All',
  'common.save': 'Save',
  'common.clear': 'Clear',
  'common.demo': 'Demo',
  'common.live': 'Live',
  'common.today': 'Today',
  'common.yesterday': 'Yesterday',
  'common.tomorrow': 'Tomorrow',
  'common.now': 'Now',
  'common.next': 'Next',
  'common.previous': 'Previous',
  'common.open': 'Open',
  'common.watch': 'Watch',
  'common.continue': 'Continue',
  'common.signedIn': 'Signed in',
  'common.signIn': 'Sign in',
  'common.minutesShort': '{n} min',
  'common.soon': 'Soon',
  'common.menu': 'Menu',
  'common.info': 'Info',

  // home.*
  'home.title': 'Home',
  'home.apps': 'Apps',
  'home.drawerSearch': 'Search',
  'home.drawerAccounts': 'Accounts',
  'home.drawerPhoneNetwork': 'Phone & Network',
  'home.drawerSettings': 'Settings',
  'home.drawerPower': 'Power',
  'home.phoneQrTitle': 'Phone Remote',
  'home.phoneQrHint': 'Open in your phone browser',
  'home.quickResume': 'Quick Resume',
  'home.quickResumeAction': 'Resume {app}',
  'home.idleDimHint': 'Press any remote button',
  'home.networkWifi': 'Wi-Fi',
  'home.networkEthernet': 'Ethernet',

  // player.*
  'player.statusPlaying': 'Playing: {title}',
  'player.statusPaused': 'Paused: {title}',
  'player.statusIdle': 'Idle',
  'player.play': 'Play',
  'player.pause': 'Pause',
  'player.stop': 'Stop',
  'player.prev': 'Prev',
  'player.next': 'Next',
  'player.fromStart': 'From start',
  'player.fromStartZero': 'From start (0:00)',
  'player.toLive': 'Live',
  'player.watchLive': 'Watch live',
  'player.behindLive': '{lag} behind live',
  'player.fineScrub': 'Fine scrub ×10',
  'player.nextAt': 'Next at {time}: {title}',
  'player.speed': 'Speed',
  'player.abr720Notice': '720p at high speed',
  'player.volume': 'Volume',
  'player.mute': 'Mute',
  'player.unmute': 'Unmute',
  'player.playerMenu': 'Player menu',
  'player.miniPlayerExpand': 'OK to expand',
  'player.modeLive': 'Live',
  'player.modeArchive': 'Archive',
  'player.modeVod': 'VOD',
  'player.jumpMinus15': '-15s',
  'player.jumpMinus10': '-10s',
  'player.jumpPlus30': '+30s',
  'player.jumpPlus1m': '+1m',
  'player.jumpPlus3m': '+3m',
  'player.nextEpisodeIn': 'Next episode in {n}s',
  'player.pipSingleDecoder': 'Preview paused during PiP',

  // sweettv.*
  'sweettv.title': 'SWEET.TV',
  'sweettv.sectionSearch': 'Search',
  'sweettv.sectionContinue': 'Continue',
  'sweettv.sectionFavourites': 'Favourites',
  'sweettv.sectionShows': 'Shows',
  'sweettv.sectionSeries': 'Series',
  'sweettv.sectionMovies': 'Movies',
  'sweettv.sectionChannels': 'TV Channels',
  'sweettv.allChannels': 'All channels',
  'sweettv.genres': 'Genres',
  'sweettv.guide': 'Programme guide',
  'sweettv.guideHelp': 'OK plays. Back closes',
  'sweettv.archive': 'Archive',
  'sweettv.noArchive': 'No archive',
  'sweettv.addFavourite': 'Add favourite',
  'sweettv.inFavourites': 'In favourites',
  'sweettv.seasonsAndEpisodes': 'Seasons & episodes',
  'sweettv.episodes': 'Episodes',
  'sweettv.seasonNumber': 'Season {n}',
  'sweettv.episodeShort': 'S{s} E{e}',
  'sweettv.nextUp': 'Watch S{s} E{e}',
  'sweettv.continueEpisode': 'S{s} E{e} from {time}',
  'sweettv.continueFrom': 'Continue from {time}',
  'sweettv.channelsCount': '{n} channel|{n} channels',
  'sweettv.episodesCount': '{n} episode|{n} episodes',
  'sweettv.seasonsCount': '{n} season|{n} seasons',
  'sweettv.airingsCount': '{n} airing|{n} airings',
  'sweettv.moreAirings': '{n} more airing|{n} more airings',
  'sweettv.channelNumber': 'Channel {n}',
  'sweettv.noChannelNumber': 'No channel {n}',
  'sweettv.noProgramInfo': 'No programme info',
  'sweettv.noContinue': 'Nothing in Continue yet',
  'sweettv.noFavourites': 'No favourites yet',
  'sweettv.searchPrompt': 'Search programmes & channels',
  'sweettv.sortPopular': 'Popular',
  'sweettv.sortImdb': 'IMDb Rating',
  'sweettv.sortNewest': 'Newest',
  'sweettv.sortAlpha': 'A-Z',
  'sweettv.comingSoon': 'Coming soon',
  'sweettv.epgSearchTiming': '{count} in {ms} ms',

  // youtube.*
  'youtube.title': 'YouTube',
  'youtube.sectionRecommendations': 'Home',
  'youtube.sectionSubscriptions': 'Subscriptions',
  'youtube.sectionWatchLater': 'Watch later',
  'youtube.sectionHistory': 'History',
  'youtube.sectionPlaylists': 'Playlists',
  'youtube.sectionTrending': 'Trending',
  'youtube.sectionSearch': 'Search',
  'youtube.kindVideo': 'Video',
  'youtube.kindChannel': 'Channel',
  'youtube.kindPlaylist': 'Playlist',
  'youtube.kindLive': 'Live',
  'youtube.needKeyTitle': 'Google API key needed',
  'youtube.needKeySub': 'Configure YouTube key on your phone',
  'youtube.signInTitle': 'Sign in to YouTube',
  'youtube.signInSub': 'Open Settings on your phone',
  'youtube.noChannelTitle': 'No YouTube channel',
  'youtube.noChannelSub': 'Create a channel in your Google account',
  'youtube.emptyTitle': 'Nothing here yet',
  'youtube.errorTitle': 'Could not load',
  'youtube.resumeAction': 'Resume from {time}',
  'youtube.videosCount': '{n} video|{n} videos',

  // remote.*
  'remote.tabWatch': 'Watch',
  'remote.tabRemote': 'Remote',
  'remote.tabSettings': 'Settings',
  'remote.modeDpad': 'D-pad',
  'remote.modeTouchpad': 'Touchpad',
  'remote.preview': 'Preview',
  'remote.drmShield': 'Video protected (DRM)',
  'remote.touchpadHint': 'Swipe moves, tap selects',
  'remote.sensitivity': 'Sensitivity',
  'remote.keyBack': 'Back',
  'remote.keyHome': 'Home',
  'remote.keyMenu': 'Menu',
  'remote.keyKeyboard': 'Keyboard',
  'remote.keySearch': 'Search',
  'remote.connected': 'Connected',
  'remote.reconnecting': 'Reconnecting…',
  'remote.disconnected': 'Disconnected',

  // cast.*
  'cast.nowOnScreen': 'Now on screen: {source}',
  'cast.returnToShell': 'Return to TV',
  'cast.stopCast': 'Stop cast',
  'cast.airplay': 'AirPlay',
  'cast.miracast': 'Miracast',
  'cast.webapp': 'Web App',
  'cast.airplayPin': 'PIN: {pin}',
  'cast.miracastHint': 'Press Win+K on Windows PC',
  'cast.webApps': 'Web Apps',

  // cec.*
  'cec.title': 'TV Power (CEC)',
  'cec.standby': 'TV Standby',
  'cec.wake': 'TV Wake',
  'cec.restart': 'Restart',
  'cec.stateOn': 'TV is On',
  'cec.stateStandby': 'TV in Standby',
  'cec.stateUnknown': 'State unknown',

  // onboarding.*
  'onboarding.title': 'Account setup',
  'onboarding.copyCode': 'Copy code',
  'onboarding.copied': 'Copied',
  'onboarding.openLink': 'Open link',
  'onboarding.renewCode': 'Renew code',
  'onboarding.stepNext': 'Next step',
  'onboarding.signInSweetTv': 'SWEET.TV Sign-in',
  'onboarding.signInYouTube': 'YouTube Sign-in',
  'onboarding.ytKeysWizard': 'YouTube Key Wizard',
  'onboarding.ytKeysDesc': '4-step personal API key setup',
  'onboarding.validateKeys': 'Validate & save',
  'onboarding.secretBlocked': 'Secrets stay on device',
  'onboarding.statusDone': 'Done',
  'onboarding.statusNow': 'Current',
  'onboarding.statusTodo': 'Todo',

  // settings.*
  'settings.title': 'Settings',
  'settings.language': 'Language',
  'settings.langRu': 'Русский',
  'settings.langUk': 'Українська',
  'settings.langEn': 'English',
  'settings.audioOutput': 'Audio output',
  'settings.audioHdmi': 'HDMI (TV)',
  'settings.audioHeadphones': '3.5mm (analog)',
  'settings.qualityCap': 'Quality cap',
  'settings.quality720': '720p',
  'settings.quality1080': '1080p',
  'settings.qualityUnlimited': 'Unlimited',
  'settings.epgIndex': 'EPG Index',
  'settings.epgIndexStats': '{channels} ch · {programs} prog',
  'settings.faultInjector': 'Demo Fault Injector',
  'settings.simulateError': 'Next cmd error',
  'settings.latency': 'Network latency',

  // errors.*
  'errors.STREAM_UNAVAILABLE': 'Stream unavailable',
  'errors.OUT_OF_WINDOW': 'Out of DVR window',
  'errors.DRM_FAILED': 'DRM playback failed',
  'errors.INVALID_COMMAND': 'Invalid command',
  'errors.CEC_UNAVAILABLE': 'HDMI-CEC unavailable',
  'errors.commandFailed': 'Command failed: {reason}',
  'errors.invalidGoogleKey': 'Invalid Google key format',
} as const;

export type TranslationKey = keyof typeof BASE_EN;
export type TranslationDictionary = Record<TranslationKey, string>;

const RU: TranslationDictionary = {
  // common.*
  'common.appName': 'Media Stick',
  'common.ok': 'OK',
  'common.back': 'Назад',
  'common.close': 'Закрыть',
  'common.cancel': 'Отмена',
  'common.retry': 'Повторить',
  'common.search': 'Поиск',
  'common.loading': 'Загрузка…',
  'common.all': 'Все',
  'common.save': 'Сохранить',
  'common.clear': 'Очистить',
  'common.demo': 'Демо',
  'common.live': 'В эфире',
  'common.today': 'Сегодня',
  'common.yesterday': 'Вчера',
  'common.tomorrow': 'Завтра',
  'common.now': 'Сейчас',
  'common.next': 'Далее',
  'common.previous': 'Назад',
  'common.open': 'Открыть',
  'common.watch': 'Смотреть',
  'common.continue': 'Продолжить',
  'common.signedIn': 'Вход выполнен',
  'common.signIn': 'Войти',
  'common.minutesShort': '{n} мин',
  'common.soon': 'Скоро',
  'common.menu': 'Меню',
  'common.info': 'Инфо',

  // home.*
  'home.title': 'Главная',
  'home.apps': 'Приложения',
  'home.drawerSearch': 'Поиск',
  'home.drawerAccounts': 'Аккаунты',
  'home.drawerPhoneNetwork': 'Телефон и сеть',
  'home.drawerSettings': 'Настройки',
  'home.drawerPower': 'Питание',
  'home.phoneQrTitle': 'Пульт на телефоне',
  'home.phoneQrHint': 'Откройте в браузере телефона',
  'home.quickResume': 'Быстрый возврат',
  'home.quickResumeAction': 'Вернуться в {app}',
  'home.idleDimHint': 'Нажмите любую кнопку',
  'home.networkWifi': 'Wi-Fi',
  'home.networkEthernet': 'Кабель',

  // player.*
  'player.statusPlaying': 'Играет: {title}',
  'player.statusPaused': 'Пауза: {title}',
  'player.statusIdle': 'Ожидание',
  'player.play': 'Играть',
  'player.pause': 'Пауза',
  'player.stop': 'Стоп',
  'player.prev': 'Пред.',
  'player.next': 'След.',
  'player.fromStart': 'С начала',
  'player.fromStartZero': 'С начала (0:00)',
  'player.toLive': 'К эфиру',
  'player.watchLive': 'Смотреть эфир',
  'player.behindLive': '{lag} от эфира',
  'player.fineScrub': 'Точно ×10',
  'player.nextAt': 'Далее в {time}: {title}',
  'player.speed': 'Скорость',
  'player.abr720Notice': '720p на высокой скорости',
  'player.volume': 'Громкость',
  'player.mute': 'Без звука',
  'player.unmute': 'Вкл. звук',
  'player.playerMenu': 'Меню плеера',
  'player.miniPlayerExpand': 'OK — на весь экран',
  'player.modeLive': 'Эфир',
  'player.modeArchive': 'Архив',
  'player.modeVod': 'Видео',
  'player.jumpMinus15': '-15с',
  'player.jumpMinus10': '-10с',
  'player.jumpPlus30': '+30с',
  'player.jumpPlus1m': '+1м',
  'player.jumpPlus3m': '+3м',
  'player.nextEpisodeIn': 'След. серия через {n} с',
  'player.pipSingleDecoder': 'Превью отключено при PiP',

  // sweettv.*
  'sweettv.title': 'SWEET.TV',
  'sweettv.sectionSearch': 'Поиск',
  'sweettv.sectionContinue': 'Продолжить',
  'sweettv.sectionFavourites': 'Избранное',
  'sweettv.sectionShows': 'Шоу',
  'sweettv.sectionSeries': 'Сериалы',
  'sweettv.sectionMovies': 'Фильмы',
  'sweettv.sectionChannels': 'ТВ-каналы',
  'sweettv.allChannels': 'Все каналы',
  'sweettv.genres': 'Жанры',
  'sweettv.guide': 'Программа передач',
  'sweettv.guideHelp': 'OK играет. Назад закрывает',
  'sweettv.archive': 'В архиве',
  'sweettv.noArchive': 'Архива нет',
  'sweettv.addFavourite': 'В избранное',
  'sweettv.inFavourites': 'В избранном',
  'sweettv.seasonsAndEpisodes': 'Сезоны и серии',
  'sweettv.episodes': 'Выпуски',
  'sweettv.seasonNumber': 'Сезон {n}',
  'sweettv.episodeShort': 'С{s} Э{e}',
  'sweettv.nextUp': 'Смотреть С{s} Э{e}',
  'sweettv.continueEpisode': 'С{s} Э{e} с {time}',
  'sweettv.continueFrom': 'Продолжить с {time}',
  'sweettv.channelsCount': '{n} канал|{n} канала|{n} каналов',
  'sweettv.episodesCount': '{n} серия|{n} серии|{n} серий',
  'sweettv.seasonsCount': '{n} сезон|{n} сезона|{n} сезонов',
  'sweettv.airingsCount': '{n} показ|{n} показа|{n} показов',
  'sweettv.moreAirings': 'ещё {n} показ|ещё {n} показа|ещё {n} показов',
  'sweettv.channelNumber': 'Канал {n}',
  'sweettv.noChannelNumber': 'Нет канала {n}',
  'sweettv.noProgramInfo': 'Нет сведений о передаче',
  'sweettv.noContinue': 'Нет начатых просмотров',
  'sweettv.noFavourites': 'Избранного пока нет',
  'sweettv.searchPrompt': 'Поиск передач и каналов',
  'sweettv.sortPopular': 'Популярные',
  'sweettv.sortImdb': 'Рейтинг IMDb',
  'sweettv.sortNewest': 'Новинки',
  'sweettv.sortAlpha': 'А-Я',
  'sweettv.comingSoon': 'Скоро — серий пока нет',
  'sweettv.epgSearchTiming': '{count} за {ms} мс',

  // youtube.*
  'youtube.title': 'YouTube',
  'youtube.sectionRecommendations': 'Главная',
  'youtube.sectionSubscriptions': 'Подписки',
  'youtube.sectionWatchLater': 'Смотреть позже',
  'youtube.sectionHistory': 'История',
  'youtube.sectionPlaylists': 'Плейлисты',
  'youtube.sectionTrending': 'В тренде',
  'youtube.sectionSearch': 'Поиск',
  'youtube.kindVideo': 'Видео',
  'youtube.kindChannel': 'Каналы',
  'youtube.kindPlaylist': 'Плейлисты',
  'youtube.kindLive': 'Эфир',
  'youtube.needKeyTitle': 'Нужен ключ Google API',
  'youtube.needKeySub': 'Настройте ключ YouTube на телефоне',
  'youtube.signInTitle': 'Войдите в YouTube',
  'youtube.signInSub': 'Откройте Настройки на телефоне',
  'youtube.noChannelTitle': 'Нет канала YouTube',
  'youtube.noChannelSub': 'Создайте канал в аккаунте Google',
  'youtube.emptyTitle': 'Пока пусто',
  'youtube.errorTitle': 'Не удалось загрузить',
  'youtube.resumeAction': 'Продолжить с {time}',
  'youtube.videosCount': '{n} видео|{n} видео|{n} видео',

  // remote.*
  'remote.tabWatch': 'Смотреть',
  'remote.tabRemote': 'Пульт',
  'remote.tabSettings': 'Настройки',
  'remote.modeDpad': 'Кнопки',
  'remote.modeTouchpad': 'Тачпад',
  'remote.preview': 'Экран ТВ',
  'remote.drmShield': 'Видео скрыто (DRM)',
  'remote.touchpadHint': 'Свайп — курсор, тап — OK',
  'remote.sensitivity': 'Чувствительность',
  'remote.keyBack': 'Назад',
  'remote.keyHome': 'Домой',
  'remote.keyMenu': 'Меню',
  'remote.keyKeyboard': 'Текст',
  'remote.keySearch': 'Поиск',
  'remote.connected': 'Подключено',
  'remote.reconnecting': 'Переподключение…',
  'remote.disconnected': 'Нет связи',

  // cast.*
  'cast.nowOnScreen': 'На экране: {source}',
  'cast.returnToShell': 'Вернуться на ТВ',
  'cast.stopCast': 'Остановить',
  'cast.airplay': 'AirPlay',
  'cast.miracast': 'Miracast',
  'cast.webapp': 'Веб-приложение',
  'cast.airplayPin': 'PIN-код: {pin}',
  'cast.miracastHint': 'Нажмите Win+K на ПК',
  'cast.webApps': 'Веб-приложения',

  // cec.*
  'cec.title': 'Питание ТВ (CEC)',
  'cec.standby': 'Выключить ТВ',
  'cec.wake': 'Включить ТВ',
  'cec.restart': 'Перезагрузка',
  'cec.stateOn': 'ТВ включён',
  'cec.stateStandby': 'ТВ в режиме сна',
  'cec.stateUnknown': 'Состояние неизвестно',

  // onboarding.*
  'onboarding.title': 'Подключение аккаунта',
  'onboarding.copyCode': 'Копировать код',
  'onboarding.copied': 'Скопировано',
  'onboarding.openLink': 'Открыть ссылку',
  'onboarding.renewCode': 'Обновить код',
  'onboarding.stepNext': 'Следующий шаг',
  'onboarding.signInSweetTv': 'Вход в SWEET.TV',
  'onboarding.signInYouTube': 'Вход в YouTube',
  'onboarding.ytKeysWizard': 'Ключ Google для YouTube',
  'onboarding.ytKeysDesc': '4 шага настройки личного ключа',
  'onboarding.validateKeys': 'Проверить и сохранить',
  'onboarding.secretBlocked': 'Секреты не отправляются',
  'onboarding.statusDone': 'Готово',
  'onboarding.statusNow': 'Сейчас',
  'onboarding.statusTodo': 'Далее',

  // settings.*
  'settings.title': 'Настройки',
  'settings.language': 'Язык',
  'settings.langRu': 'Русский',
  'settings.langUk': 'Українська',
  'settings.langEn': 'English',
  'settings.audioOutput': 'Вывод звука',
  'settings.audioHdmi': 'HDMI (ТВ)',
  'settings.audioHeadphones': '3.5 мм (наушники)',
  'settings.qualityCap': 'Качество видео',
  'settings.quality720': '720p',
  'settings.quality1080': '1080p',
  'settings.qualityUnlimited': 'Без лимита',
  'settings.epgIndex': 'Индекс EPG',
  'settings.epgIndexStats': '{channels} кан. · {programs} прогр.',
  'settings.faultInjector': 'Тест сбоя (Demo)',
  'settings.simulateError': 'Ошибка команды',
  'settings.latency': 'Задержка сети',

  // errors.*
  'errors.STREAM_UNAVAILABLE': 'Поток недоступен',
  'errors.OUT_OF_WINDOW': 'За пределами архива',
  'errors.DRM_FAILED': 'Ошибка защиты DRM',
  'errors.INVALID_COMMAND': 'Неверная команда',
  'errors.CEC_UNAVAILABLE': 'HDMI-CEC недоступен',
  'errors.commandFailed': 'Команда не выполнена: {reason}',
  'errors.invalidGoogleKey': 'Неверный формат ключа Google',
};

const UK: TranslationDictionary = {
  // common.*
  'common.appName': 'Media Stick',
  'common.ok': 'OK',
  'common.back': 'Назад',
  'common.close': 'Закрити',
  'common.cancel': 'Скасувати',
  'common.retry': 'Повторити',
  'common.search': 'Пошук',
  'common.loading': 'Завантаження…',
  'common.all': 'Усі',
  'common.save': 'Зберегти',
  'common.clear': 'Очистити',
  'common.demo': 'Демо',
  'common.live': 'В ефірі',
  'common.today': 'Сьогодні',
  'common.yesterday': 'Вчора',
  'common.tomorrow': 'Завтра',
  'common.now': 'Зараз',
  'common.next': 'Далі',
  'common.previous': 'Назад',
  'common.open': 'Відкрити',
  'common.watch': 'Дивитись',
  'common.continue': 'Продовжити',
  'common.signedIn': 'Вхід виконано',
  'common.signIn': 'Увійти',
  'common.minutesShort': '{n} хв',
  'common.soon': 'Незабаром',
  'common.menu': 'Меню',
  'common.info': 'Інфо',

  // home.*
  'home.title': 'Головна',
  'home.apps': 'Додатки',
  'home.drawerSearch': 'Пошук',
  'home.drawerAccounts': 'Акаунти',
  'home.drawerPhoneNetwork': 'Телефон і мережа',
  'home.drawerSettings': 'Налаштування',
  'home.drawerPower': 'Живлення',
  'home.phoneQrTitle': 'Пульт на телефоні',
  'home.phoneQrHint': 'Відкрийте у браузері телефона',
  'home.quickResume': 'Швидке повернення',
  'home.quickResumeAction': 'Повернутися в {app}',
  'home.idleDimHint': 'Натисніть будь-яку кнопку',
  'home.networkWifi': 'Wi-Fi',
  'home.networkEthernet': 'Кабель',

  // player.*
  'player.statusPlaying': 'Грає: {title}',
  'player.statusPaused': 'Пауза: {title}',
  'player.statusIdle': 'Очікування',
  'player.play': 'Грати',
  'player.pause': 'Пауза',
  'player.stop': 'Стоп',
  'player.prev': 'Попер.',
  'player.next': 'Наст.',
  'player.fromStart': 'Спочатку',
  'player.fromStartZero': 'Спочатку (0:00)',
  'player.toLive': 'До ефіру',
  'player.watchLive': 'Дивитись ефір',
  'player.behindLive': '{lag} від ефіру',
  'player.fineScrub': 'Точно ×10',
  'player.nextAt': 'Далі о {time}: {title}',
  'player.speed': 'Швидкість',
  'player.abr720Notice': '720p на високій швидкості',
  'player.volume': 'Гучність',
  'player.mute': 'Без звуку',
  'player.unmute': 'Увімк. звук',
  'player.playerMenu': 'Меню плеєра',
  'player.miniPlayerExpand': 'OK — на весь екран',
  'player.modeLive': 'Ефір',
  'player.modeArchive': 'Архів',
  'player.modeVod': 'Відео',
  'player.jumpMinus15': '-15с',
  'player.jumpMinus10': '-10с',
  'player.jumpPlus30': '+30с',
  'player.jumpPlus1m': '+1хв',
  'player.jumpPlus3m': '+3хв',
  'player.nextEpisodeIn': 'Наст. серія через {n} с',
  'player.pipSingleDecoder': 'Прев’ю вимкнено при PiP',

  // sweettv.*
  'sweettv.title': 'SWEET.TV',
  'sweettv.sectionSearch': 'Пошук',
  'sweettv.sectionContinue': 'Продовжити',
  'sweettv.sectionFavourites': 'Обране',
  'sweettv.sectionShows': 'Шоу',
  'sweettv.sectionSeries': 'Серіали',
  'sweettv.sectionMovies': 'Фільми',
  'sweettv.sectionChannels': 'ТБ-канали',
  'sweettv.allChannels': 'Усі канали',
  'sweettv.genres': 'Жанри',
  'sweettv.guide': 'Програма передач',
  'sweettv.guideHelp': 'OK грає. Назад закриває',
  'sweettv.archive': 'В архіві',
  'sweettv.noArchive': 'Архіву немає',
  'sweettv.addFavourite': 'В обране',
  'sweettv.inFavourites': 'В обраному',
  'sweettv.seasonsAndEpisodes': 'Сезони та серії',
  'sweettv.episodes': 'Випуски',
  'sweettv.seasonNumber': 'Сезон {n}',
  'sweettv.episodeShort': 'С{s} Е{e}',
  'sweettv.nextUp': 'Дивитись С{s} Е{e}',
  'sweettv.continueEpisode': 'С{s} Е{e} з {time}',
  'sweettv.continueFrom': 'Продовжити з {time}',
  'sweettv.channelsCount': '{n} канал|{n} канали|{n} каналів',
  'sweettv.episodesCount': '{n} серія|{n} серії|{n} серій',
  'sweettv.seasonsCount': '{n} сезон|{n} сезони|{n} сезонів',
  'sweettv.airingsCount': '{n} показ|{n} покази|{n} показів',
  'sweettv.moreAirings': 'ще {n} показ|ще {n} покази|ще {n} показів',
  'sweettv.channelNumber': 'Канал {n}',
  'sweettv.noChannelNumber': 'Немає каналу {n}',
  'sweettv.noProgramInfo': 'Немає відомостей про передачу',
  'sweettv.noContinue': 'Немає розпочатих переглядів',
  'sweettv.noFavourites': 'Обраного поки немає',
  'sweettv.searchPrompt': 'Пошук передач і каналів',
  'sweettv.sortPopular': 'Популярні',
  'sweettv.sortImdb': 'Рейтинг IMDb',
  'sweettv.sortNewest': 'Новинки',
  'sweettv.sortAlpha': 'А-Я',
  'sweettv.comingSoon': 'Незабаром — серій ще немає',
  'sweettv.epgSearchTiming': '{count} за {ms} мс',

  // youtube.*
  'youtube.title': 'YouTube',
  'youtube.sectionRecommendations': 'Головна',
  'youtube.sectionSubscriptions': 'Підписки',
  'youtube.sectionWatchLater': 'Дивитись пізніше',
  'youtube.sectionHistory': 'Історія',
  'youtube.sectionPlaylists': 'Плейлисти',
  'youtube.sectionTrending': 'У тренді',
  'youtube.sectionSearch': 'Пошук',
  'youtube.kindVideo': 'Відео',
  'youtube.kindChannel': 'Канали',
  'youtube.kindPlaylist': 'Плейлисти',
  'youtube.kindLive': 'Ефір',
  'youtube.needKeyTitle': 'Потрібен ключ Google API',
  'youtube.needKeySub': 'Налаштуйте ключ YouTube на телефоні',
  'youtube.signInTitle': 'Увійдіть у YouTube',
  'youtube.signInSub': 'Відкрийте Налаштування на телефоні',
  'youtube.noChannelTitle': 'Немає каналу YouTube',
  'youtube.noChannelSub': 'Створіть канал в акаунті Google',
  'youtube.emptyTitle': 'Поки порожньо',
  'youtube.errorTitle': 'Не вдалося завантажити',
  'youtube.resumeAction': 'Продовжити з {time}',
  'youtube.videosCount': '{n} відео|{n} відео|{n} відео',

  // remote.*
  'remote.tabWatch': 'Дивитись',
  'remote.tabRemote': 'Пульт',
  'remote.tabSettings': 'Налаштування',
  'remote.modeDpad': 'Кнопки',
  'remote.modeTouchpad': 'Тачпад',
  'remote.preview': 'Екран ТБ',
  'remote.drmShield': 'Відео приховано (DRM)',
  'remote.touchpadHint': 'Свайп — курсор, тап — OK',
  'remote.sensitivity': 'Чутливість',
  'remote.keyBack': 'Назад',
  'remote.keyHome': 'Додому',
  'remote.keyMenu': 'Меню',
  'remote.keyKeyboard': 'Текст',
  'remote.keySearch': 'Пошук',
  'remote.connected': 'Підключено',
  'remote.reconnecting': 'Перепідключення…',
  'remote.disconnected': 'Немає зв’язку',

  // cast.*
  'cast.nowOnScreen': 'На екрані: {source}',
  'cast.returnToShell': 'Повернутися на ТБ',
  'cast.stopCast': 'Зупинити',
  'cast.airplay': 'AirPlay',
  'cast.miracast': 'Miracast',
  'cast.webapp': 'Веб-додаток',
  'cast.airplayPin': 'PIN-код: {pin}',
  'cast.miracastHint': 'Натисніть Win+K на ПК',
  'cast.webApps': 'Веб-додатки',

  // cec.*
  'cec.title': 'Живлення ТБ (CEC)',
  'cec.standby': 'Вимкнути ТБ',
  'cec.wake': 'Увімкнути ТБ',
  'cec.restart': 'Перезавантаження',
  'cec.stateOn': 'ТБ увімкнено',
  'cec.stateStandby': 'ТБ у режимі сну',
  'cec.stateUnknown': 'Стан невідомий',

  // onboarding.*
  'onboarding.title': 'Підключення акаунта',
  'onboarding.copyCode': 'Копіювати код',
  'onboarding.copied': 'Скопійовано',
  'onboarding.openLink': 'Відкрити посилання',
  'onboarding.renewCode': 'Оновити код',
  'onboarding.stepNext': 'Наступний крок',
  'onboarding.signInSweetTv': 'Вхід у SWEET.TV',
  'onboarding.signInYouTube': 'Вхід у YouTube',
  'onboarding.ytKeysWizard': 'Ключ Google для YouTube',
  'onboarding.ytKeysDesc': '4 кроки налаштування ключа',
  'onboarding.validateKeys': 'Перевірити і зберегти',
  'onboarding.secretBlocked': 'Секрети не надсилаються',
  'onboarding.statusDone': 'Готово',
  'onboarding.statusNow': 'Зараз',
  'onboarding.statusTodo': 'Далі',

  // settings.*
  'settings.title': 'Налаштування',
  'settings.language': 'Мова',
  'settings.langRu': 'Русский',
  'settings.langUk': 'Українська',
  'settings.langEn': 'English',
  'settings.audioOutput': 'Вивід звуку',
  'settings.audioHdmi': 'HDMI (ТБ)',
  'settings.audioHeadphones': '3.5 мм (навушники)',
  'settings.qualityCap': 'Якість відео',
  'settings.quality720': '720p',
  'settings.quality1080': '1080p',
  'settings.qualityUnlimited': 'Без ліміту',
  'settings.epgIndex': 'Індекс EPG',
  'settings.epgIndexStats': '{channels} кан. · {programs} прогр.',
  'settings.faultInjector': 'Тест збою (Demo)',
  'settings.simulateError': 'Помилка команди',
  'settings.latency': 'Затримка мережі',

  // errors.*
  'errors.STREAM_UNAVAILABLE': 'Потік недоступний',
  'errors.OUT_OF_WINDOW': 'За межами архіву',
  'errors.DRM_FAILED': 'Помилка захисту DRM',
  'errors.INVALID_COMMAND': 'Невірна команда',
  'errors.CEC_UNAVAILABLE': 'HDMI-CEC недоступний',
  'errors.commandFailed': 'Команду не виконано: {reason}',
  'errors.invalidGoogleKey': 'Невірний формат ключа Google',
};

export const DICTIONARIES: Record<LocaleCode, TranslationDictionary> = {
  ru: RU,
  uk: UK,
  en: BASE_EN,
};

const SUBTITLE_KEYS = new Set<TranslationKey>([
  'home.phoneQrHint',
  'player.statusPlaying',
  'player.statusPaused',
  'player.nextAt',
  'sweettv.noProgramInfo',
  'sweettv.noContinue',
  'sweettv.searchPrompt',
  'sweettv.comingSoon',
  'youtube.needKeySub',
  'youtube.signInSub',
  'youtube.noChannelSub',
  'cast.miracastHint',
  'onboarding.ytKeysDesc',
  'settings.epgIndexStats',
  'errors.commandFailed',
  'errors.invalidGoogleKey',
]);

export function slavicPluralForm(n: number): 0 | 1 | 2 {
  const absN = Math.abs(Math.trunc(n));
  const mod10 = absN % 10;
  const mod100 = absN % 100;
  if (mod10 === 1 && mod100 !== 11) {
    return 0;
  }
  if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) {
    return 1;
  }
  return 2;
}

function interpolate(
  template: string,
  params?: Record<string, string | number>
): string {
  if (!params) return template;
  return template.replace(/\{([a-zA-Z0-9_]+)\}/g, (match, name) => {
    if (Object.prototype.hasOwnProperty.call(params, name)) {
      return String(params[name]);
    }
    return match;
  });
}

export function pluralize(
  locale: LocaleCode,
  n: number,
  formsPipeDelimited: string,
  params?: Record<string, string | number>
): string {
  const parts = formsPipeDelimited.split('|');
  let chosen: string;
  if (locale === 'en') {
    const idx = Math.abs(n) === 1 ? 0 : 1;
    chosen = parts[idx] ?? parts[parts.length - 1] ?? formsPipeDelimited;
  } else {
    const idx = slavicPluralForm(n);
    chosen = parts[idx] ?? parts[parts.length - 1] ?? formsPipeDelimited;
  }
  return interpolate(chosen, { n, ...params });
}

export function t(
  locale: LocaleCode,
  key: TranslationKey,
  params?: Record<string, string | number>
): string {
  const dict = DICTIONARIES[locale] ?? DICTIONARIES[DEFAULT_LOCALE];
  const raw = dict[key] ?? DICTIONARIES.en[key] ?? key;
  if (raw.includes('|') && params && typeof params.n === 'number') {
    return pluralize(locale, params.n, raw, params);
  }
  return interpolate(raw, params);
}

export const SECTION_TRANSLATION_KEYS = {
  channels: 'sweettv.sectionChannels',
  movies: 'sweettv.sectionMovies',
  series: 'sweettv.sectionSeries',
  shows: 'sweettv.sectionShows',
  favourites: 'sweettv.sectionFavourites',
  continue: 'sweettv.sectionContinue',
  search: 'sweettv.sectionSearch',
  recommendations: 'youtube.sectionRecommendations',
  subscriptions: 'youtube.sectionSubscriptions',
  watch_later: 'youtube.sectionWatchLater',
  history: 'youtube.sectionHistory',
  playlists: 'youtube.sectionPlaylists',
  trending: 'youtube.sectionTrending',
} as const satisfies Record<string, TranslationKey>;

export type SectionId = keyof typeof SECTION_TRANSLATION_KEYS;

export function tSection(locale: LocaleCode, sectionId: string): string {
  const key = (SECTION_TRANSLATION_KEYS as Record<string, TranslationKey | undefined>)[
    sectionId
  ];
  return key ? t(locale, key) : sectionId;
}

export function getLocaleDictionary(
  locale: LocaleCode
): TranslationDictionary {
  return DICTIONARIES[locale] ?? DICTIONARIES[DEFAULT_LOCALE];
}

function extractPlaceholders(template: string): string[] {
  const found = new Set<string>();
  const rx = /\{([a-zA-Z0-9_]+)\}/g;
  let m: RegExpExecArray | null;
  while ((m = rx.exec(template)) !== null) {
    found.add(m[1]);
  }
  return Array.from(found).sort();
}

export interface TranslationValidationResult {
  valid: boolean;
  errors: string[];
}

export function validateTranslations(): TranslationValidationResult {
  const errors: string[] = [];
  const baseKeys = Object.keys(DICTIONARIES.en).sort() as TranslationKey[];

  for (const locale of SUPPORTED_LOCALES) {
    const dict = DICTIONARIES[locale];
    const keys = Object.keys(dict).sort();

    for (const k of baseKeys) {
      if (!Object.prototype.hasOwnProperty.call(dict, k)) {
        errors.push(`Missing key "${k}" in locale "${locale}"`);
      }
    }
    for (const k of keys) {
      if (!Object.prototype.hasOwnProperty.call(DICTIONARIES.en, k)) {
        errors.push(`Extra key "${k}" in locale "${locale}"`);
      }
    }
  }

  for (const key of baseKeys) {
    const enVal = DICTIONARIES.en[key];
    const enPlaceholders = extractPlaceholders(enVal).join(',');
    const isPlural = enVal.includes('|');

    for (const locale of SUPPORTED_LOCALES) {
      const val = DICTIONARIES[locale][key];
      if (typeof val !== 'string' || val.trim().length === 0) {
        errors.push(`Empty translation for "${key}" in "${locale}"`);
        continue;
      }

      const placeholders = extractPlaceholders(val).join(',');
      if (placeholders !== enPlaceholders) {
        errors.push(
          `Placeholder mismatch for "${key}" in "${locale}": expected [${enPlaceholders}], got [${placeholders}]`
        );
      }

      if (isPlural) {
        const forms = val.split('|');
        const expectedForms = locale === 'en' ? 2 : 3;
        if (forms.length !== expectedForms) {
          errors.push(
            `Plural form count mismatch for "${key}" in "${locale}": expected ${expectedForms}, got ${forms.length}`
          );
        }
        for (const form of forms) {
          if (form.length > 28) {
            errors.push(
              `Plural form exceeds 28 chars for "${key}" in "${locale}": "${form}" (${form.length})`
            );
          }
        }
      } else {
        const limit = SUBTITLE_KEYS.has(key) ? 64 : 28;
        if (val.length > limit) {
          errors.push(
            `Length budget (${limit}) exceeded for "${key}" in "${locale}": "${val}" (${val.length})`
          );
        }
      }
    }
  }

  return {
    valid: errors.length === 0,
    errors,
  };
}
