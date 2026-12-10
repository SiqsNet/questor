// Widget szybkiej zmiany wyglądu w stopce paska bocznego: język, motyw kolorów i tryb. Widoczny zawsze (tryb jasny/ciemny/systemowy nie zależy od wtyczek); wtyczki dokładają języki i motywy kolorów.
import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from 'react';
import { Check, Monitor, Moon, Sun } from 'lucide-react';
import type { Appearance, Plugin, Theme } from '../types';
import { tr } from '../i18n';

type Props = { appearance: Appearance; plugins: Plugin[]; change: (next: Partial<Appearance>) => Promise<void> };

export function QuickSwitch({ appearance, plugins, change }: Props) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const enabled = plugins.filter(p => p.enabled);
  const items = () => [...(menu.current?.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]') ?? [])];
  const close = (refocus: boolean) => { setOpen(false); if (refocus) button.current?.focus(); };
  useEffect(() => {
    if (!open) return;
    // Po otwarciu fokus na zaznaczonej pozycji (albo pierwszej).
    const list = items(); (list.find(i => i.getAttribute('aria-checked') === 'true') ?? list[0])?.focus();
    const outside = (event: MouseEvent) => { if (!root.current?.contains(event.target as Node)) setOpen(false); };
    document.addEventListener('mousedown', outside);
    return () => document.removeEventListener('mousedown', outside);
  }, [open]);
  const onMenuKey = (event: ReactKeyboardEvent) => {
    const list = items(); const index = list.indexOf(document.activeElement as HTMLButtonElement);
    const move = (next: number) => { event.preventDefault(); list[(next + list.length) % list.length]?.focus(); };
    if (event.key === 'ArrowDown') move(index + 1);
    else if (event.key === 'ArrowUp') move(index - 1);
    else if (event.key === 'Home') move(0);
    else if (event.key === 'End') move(list.length - 1);
    else if (event.key === 'Escape' || event.key === 'Tab') { if (event.key === 'Escape') event.preventDefault(); close(event.key === 'Escape'); }
  };
  const languages = [{ id: 'pl', name: tr('settings.appearance.language.polish'), code: 'PL' },
    ...enabled.filter(p => p.type === 'language').map(p => ({ id: p.id, name: p.name, code: String(p.payload.data?.locale ?? p.id).split('-')[0].toUpperCase() }))];
  const themes = [{ id: 'default', name: tr('quick_switch.default_theme') }, ...enabled.filter(p => p.type === 'theme').map(p => ({ id: p.id, name: p.name }))];
  const modes: { id: Theme; name: string; icon: ReactNode }[] = [
    { id: 'light', name: tr('quick_switch.mode_light'), icon: <Sun size={14}/> },
    { id: 'dark', name: tr('quick_switch.mode_dark'), icon: <Moon size={14}/> },
    { id: 'system', name: tr('quick_switch.mode_system'), icon: <Monitor size={14}/> }];
  const code = languages.find(l => l.id === appearance.language)?.code ?? 'PL';
  const modeIcon = modes.find(m => m.id === appearance.theme)?.icon ?? <Monitor size={14}/>;
  const pick = (next: Partial<Appearance>) => { close(true); void change(next); };
  const item = (key: string, checked: boolean, label: string, onClick: () => void, icon?: ReactNode) =>
    <button type="button" role="menuitemradio" aria-checked={checked} key={key} tabIndex={-1} onClick={onClick}>{icon}<span>{label}</span>{checked && <Check size={13}/>}</button>;
  const group = (label: string, children: ReactNode) => <div role="group" aria-label={label}><div className="quick-switch-group" aria-hidden="true">{label}</div>{children}</div>;
  const current = `${languages.find(l => l.id === appearance.language)?.name ?? languages[0].name}, ${modes.find(m => m.id === appearance.theme)?.name ?? ''}`;
  return <div className="quick-switch" ref={root}>
    <button type="button" ref={button} aria-haspopup="menu" aria-expanded={open} aria-label={`${tr('quick_switch.label')}: ${current}`} title={tr('quick_switch.label')} onClick={() => setOpen(!open)}><span>{code}</span>{modeIcon}</button>
    {open && <div className="quick-switch-menu" role="menu" aria-label={tr('quick_switch.label')} ref={menu} onKeyDown={onMenuKey}>
      {group(tr('quick_switch.language'), languages.map(l => item('lang-' + l.id, appearance.language === l.id, l.name, () => pick({ language: l.id }))))}
      {themes.length > 1 && group(tr('quick_switch.color_theme'), themes.map(t => item('theme-' + t.id, appearance.color_theme === t.id, t.name, () => pick({ color_theme: t.id }))))}
      {group(tr('quick_switch.mode'), modes.map(m => item('mode-' + m.id, appearance.theme === m.id, m.name, () => pick({ theme: m.id }), m.icon)))}
    </div>}
  </div>;
}
