// Typowane klucze tłumaczeń: literówka w kluczu `t('…')` jest błędem `tsc`.
import 'i18next';
import type pl from './pl.json';

declare module 'i18next' {
  interface CustomTypeOptions {
    defaultNS: 'translation';
    resources: { translation: typeof pl };
    keySeparator: false;
    nsSeparator: false;
    returnNull: false;
  }
}
