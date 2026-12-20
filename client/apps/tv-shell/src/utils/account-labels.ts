import type { LocaleCode } from '@tvos/protocol';

export interface AccountActionLabels {
  signOut: string;
  connect: string;
  notConnected: string;
}

export function getAccountActionLabels(locale: LocaleCode): AccountActionLabels {
  if (locale === 'ru') {
    return {
      signOut: 'Выйти',
      connect: 'Подключить',
      notConnected: 'Не подключено',
    };
  }
  if (locale === 'uk') {
    return {
      signOut: 'Вийти',
      connect: 'Підключити',
      notConnected: 'Не підключено',
    };
  }
  return {
    signOut: 'Sign out',
    connect: 'Connect',
    notConnected: 'Not connected',
  };
}
