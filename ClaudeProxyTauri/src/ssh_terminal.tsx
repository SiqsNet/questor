import { useEffect, useRef, useState, type FormEvent, type PointerEvent } from 'react';
import { createPortal } from 'react-dom';
import { Channel, invoke } from '@tauri-apps/api/core';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { ClipboardPaste, Copy, PanelRight, Maximize, Maximize2, Minimize, Minimize2, Minus, Plug, Plus, SquareTerminal, Terminal as TerminalIcon, Unplug, X } from 'lucide-react';
import '@xterm/xterm/css/xterm.css';
import { api } from './api';
import { groupSshProfiles } from './ssh_profiles';
import { localShellNames } from './ssh_terminal_names';
import { isWindows } from './platform';
import type { ProjectMemoryEntry, SshProfile } from './types';
import { tr } from './i18n';
import { TerminalSplitter } from './terminal_splitter';

type TerminalEvent = { type: 'output'; bytes: number[] } | { type: 'exited'; code: number | null } | { type: 'ready' };
type Phase = 'idle' | 'connecting' | 'open' | 'closing';
type Session = { id: string; ready: Promise<void>; output: Channel<TerminalEvent> };
/** `dock`: panel przypięty do prawej krawędzi, rozmowa zwęża się obok (praca agenta widoczna obok czatu). */
type Layout = 'window' | 'maximized' | 'dock';
type Login = 'auto' | 'password' | 'key';
export type SshConnectionPreset = { target: string; login: Login; identityFile: string; username: string; hostKey: string; port: number | null; profileSelection: string };
type Prefs = { layout: Layout; fontSize: number; width?: number; height?: number };

// Układ okna jest wspólny dla wszystkich rozmów i pamiętany lokalnie (jak w konsoli Proxmoxa).
const PREFS_KEY = 'cpt.sshTerminal.v1';
function loadPrefs(): Prefs {
  try {
    const value = JSON.parse(localStorage.getItem(PREFS_KEY) ?? '{}') as Partial<Prefs>;
    return { layout: value.layout === 'maximized' || value.layout === 'dock' ? value.layout : 'window', fontSize: Math.min(24, Math.max(10, Number(value.fontSize) || 14)),
      width: Number(value.width) || undefined, height: Number(value.height) || undefined };
  } catch { return { layout: 'window', fontSize: 14 }; }
}
function savePrefs(prefs: Prefs) { try { localStorage.setItem(PREFS_KEY, JSON.stringify(prefs)); } catch { /* brak pamięci lokalnej */ } }

/** Automatyczne odpowiedzi emulatora (pozycja kursora, identyfikacja): przechodzą także przy klawiaturze oddanej agentowi. */
const terminalReport = /^\x1b\[(\d+;\d+R|\??[\d;]*c)$/;

function disconnect(id: string) {
  return invoke<void>('ssh_terminal_close', { id });
}

/** Powłoki terminala lokalnego dostępne na tym systemie (pozycje „Ten komputer” na liście sesji). */
const localShells = isWindows ? ['pwsh', 'powershell'] : ['bash', 'pwsh'];

export default function SshTerminal({ initialTarget, projectFolder, visible, hide, sharedConversation, setSharedConversation, conversation, onShared, onConnectedChange, agentBusy = false, autoStart, onDockChange, duplicateConnection, onDuplicate }: {
  agentBusy?: boolean;
  duplicateConnection?: SshConnectionPreset;
  onDuplicate?: (connection: SshConnectionPreset) => void;
  /** Czy widoczny terminal jest przypięty z prawej (App zwęża wtedy obszar rozmowy i nie chowa terminala po kliknięciu w czat). */
  onDockChange?: (docked: boolean) => void;
  initialTarget: string;
  /** Terminal otwarty automatycznie dla agenta: od razu uruchom tę powłokę lokalną (bash, pwsh, powershell) i udostępnij ją rozmowie. */
  autoStart?: string;
  /** Zmiana stanu sesji: czy działa i (dla terminala lokalnego) klucz powłoki; '' = SSH. */
  onConnectedChange?: (connected: boolean, local: string) => void;
  projectFolder: string;
  visible: boolean;
  hide: () => void;
  sharedConversation: string | null;
  setSharedConversation: (id: string | null) => void;
  conversation: string;
  onShared: (keepVisible: boolean) => void;
}) {
  const [takeover, setTakeover] = useState<{ id: string; owner: string } | null>(null);
  const cancelTakeover = useRef<HTMLButtonElement>(null);
  useEffect(() => { if (takeover) cancelTakeover.current?.focus(); }, [takeover]);
  const manualOnly = !!duplicateConnection;
  const [target, setTarget] = useState(duplicateConnection?.target ?? initialTarget);
  const [phase, setPhase] = useState<Phase>('idle');
  useEffect(() => { if (!visible || phase !== 'open' || !sharedConversation) setTakeover(null); }, [visible, phase, sharedConversation]);
  const [status, setStatus] = useState('');
  const [login, setLogin] = useState<Login>(duplicateConnection?.login ?? 'auto');
  const password = login === 'password';
  const keyMode = login === 'key';
  const [identityFile, setIdentityFile] = useState(duplicateConnection?.identityFile ?? '');
  const [username, setUsername] = useState(duplicateConnection?.username ?? '');
  const [hostKey, setHostKey] = useState(duplicateConnection?.hostKey ?? '');
  const [port, setPort] = useState<number | null>(duplicateConnection?.port ?? null);
  const [profileSelection, setProfileSelection] = useState(duplicateConnection?.profileSelection ?? '');
  const [profiles, setProfiles] = useState<SshProfile[]>([]);
  const [projectAliases, setProjectAliases] = useState<ProjectMemoryEntry[]>([]);
  const groups = groupSshProfiles(profiles);
  const aliases = projectAliases.filter(alias => !profiles.some(profile =>
    !profile.password && !profile.port && !profile.host_key && profile.target.toLowerCase() === alias.title.toLowerCase()));
  const hasSelectedProfile = profiles.some(profile => 'profile:' + profile.id === profileSelection)
    || aliases.some(alias => 'project:' + alias.id === profileSelection);
  const [shellReady, setShellReady] = useState(false);
  const [sharing, setSharing] = useState(false);
  const [position, setPosition] = useState<{ x: number; y: number } | null>(null);
  const panelRef = useRef<HTMLElement>(null);
  const drag = useRef<{ x: number; y: number } | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const screenRef = useRef<HTMLDivElement>(null);
  const terminalRef = useRef<Terminal | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const prefsRef = useRef<Prefs>(loadPrefs());
  // Terminal otwarty automatycznie dla agenta startuje przypięty z prawej, żeby nie zasłaniał rozmowy.
  const [layout, setLayout] = useState<Layout>(manualOnly ? 'window' : autoStart ? 'dock' : prefsRef.current.layout);
  const connectedPreset = useRef<SshConnectionPreset | null>(null);
  const [fontSize, setFontSize] = useState(prefsRef.current.fontSize);
  const [fullscreen, setFullscreen] = useState(false);
  const [dimensions, setDimensions] = useState('');
  const [connectedTarget, setConnectedTarget] = useState('');
  const sessionRef = useRef<Session | null>(null);
  const mounted = useRef(false);
  // Klawiatura oddana agentowi: xterm zostaje aktywny (odpowiada powłoce na zapytania terminala), a znaki z klawiatury są odrzucane.
  const sharedRef = useRef(false);
  sharedRef.current = !!sharedConversation;
  // Kliknięcie w terminal albo naciśnięcie klawisza przy sesji udostępnionej agentowi odbiera ją agentowi i przejmuje klawiaturę (od razu można pisać).
  const takeOverRef = useRef<(typed?: string) => void>(() => {});
  // Wybór w formularzu ('' = SSH) i powłoka działającej/ostatniej sesji; okno pokazuje tę drugą, gdy sesja trwa.
  const [localChoice, setLocalChoice] = useState('');
  const [sessionLocal, setSessionLocal] = useState('');
  const local = phase !== 'idle' ? sessionLocal : localChoice;
  const localName = local ? localShellNames[local] ?? local : '';

  useEffect(() => {
    const screen = screenRef.current!;
    const terminal = new Terminal({
      cursorBlink: true,
      disableStdin: true,
      fontSize: prefsRef.current.fontSize,
      fontFamily: "'DejaVu Sans Mono', 'Ubuntu Mono', 'Cascadia Mono', Consolas, 'Liberation Mono', monospace",
      scrollback: 10000,
      theme: { background: '#111315', foreground: '#e5e7eb', cursor: '#e5e7eb', selectionBackground: '#3b4252' },
    });
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(screen);
    fitRef.current = fit;
    terminalRef.current = terminal;
    mounted.current = true;
    // Dopasowanie po każdej zmianie rozmiaru okna, układu, pełnego ekranu i czcionki; serwer dostaje nowe kolumny i wiersze (SIGWINCH).
    let frame = 0;
    const refit = () => { cancelAnimationFrame(frame); frame = requestAnimationFrame(() => { if (screen.clientWidth > 0 && screen.clientHeight > 0) fit.fit(); }); };
    refit();
    setDimensions(`${terminal.cols}×${terminal.rows}`);

    const observer = new ResizeObserver(refit);
    observer.observe(screen);
    // Ctrl+C kopiuje zaznaczenie; bez zaznaczenia pozostaje przerwaniem polecenia.
    // Ctrl+Shift+C / Ctrl+Shift+V zachowują dotychczasowe kopiowanie i wklejanie.
    terminal.attachCustomKeyEventHandler(event => {
      if (event.type !== 'keydown' || !event.ctrlKey || event.altKey || event.metaKey) return true;
      const key = event.key.toLowerCase();
      if (key === 'c' && (event.shiftKey || terminal.hasSelection())) { event.preventDefault(); void copySelectionRef.current(); return false; }
      if (key === 'v' && event.shiftKey) { event.preventDefault(); void pasteRef.current(); return false; }
      return true;
    });
    const dimensions = terminal.onResize(({ cols, rows }) => {
      setDimensions(`${cols}×${rows}`);
      const session = sessionRef.current;
      if (session) void session.ready.then(() => {
        if (sessionRef.current === session) return invoke('ssh_terminal_resize', { id: session.id, cols, rows });
      }).catch(() => {});
    });
    let input = Promise.resolve();
    let pending = 0;
    const keyboard = terminal.onData(data => {
      const session = sessionRef.current;
      if (!session) return;
      if (sharedRef.current && !terminalReport.test(data)) { takeOverRef.current(data); return; }
      if (data.length > 16384 || pending + data.length > 65536) {
        setStatus(tr('ssh_terminal.terminal_przyjmuje_wklejanie_w_mniejszych'));
        return;
      }
      pending += data.length;
      input = input.then(async () => {
        await session.ready;
        if (sessionRef.current === session) {
          await invoke('ssh_terminal_input', { id: session.id, data });
        }
      }).catch(() => {
        if (mounted.current && sessionRef.current === session) setStatus(tr('ssh_terminal.terminal_nie_przyjal_danych'));
      }).finally(() => { pending -= data.length; });
    });

    return () => {
      mounted.current = false;
      const session = sessionRef.current;
      sessionRef.current = null;
      if (session) {
        session.output.onmessage = () => {};
        void session.ready.then(() => disconnect(session.id)).catch(() => {});
      }
      keyboard.dispose();
      dimensions.dispose();
      observer.disconnect();
      cancelAnimationFrame(frame);
      fitRef.current = null;
      terminal.dispose();
      terminalRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (visible) {
      if (phase === 'idle') inputRef.current?.focus();
      else terminalRef.current?.focus();
    }
  }, [visible, phase]);

  useEffect(() => {
    const terminal = terminalRef.current;
    if (!terminal) return;
    terminal.options.fontSize = fontSize;
    requestAnimationFrame(() => fitRef.current?.fit());
    prefsRef.current = { ...prefsRef.current, fontSize, layout };
    if (!manualOnly) savePrefs(prefsRef.current);
  }, [fontSize, layout]);

  useEffect(() => {
    const change = () => setFullscreen(document.fullscreenElement === panelRef.current);
    document.addEventListener('fullscreenchange', change);
    return () => document.removeEventListener('fullscreenchange', change);
  }, []);

  useEffect(() => {
    // Rozmiar okna zmieniony uchwytem w rogu zapamiętujemy dla kolejnych sesji.
    const panel = panelRef.current;
    if (!panel) return;
    let timer = 0;
    const observer = new ResizeObserver(() => {
      if (manualOnly || layout !== 'window' || document.fullscreenElement || panel.hidden) return;
      window.clearTimeout(timer);
      timer = window.setTimeout(() => { prefsRef.current = { ...prefsRef.current, width: panel.offsetWidth, height: panel.offsetHeight }; savePrefs(prefsRef.current); }, 300);
    });
    observer.observe(panel);
    return () => { observer.disconnect(); window.clearTimeout(timer); };
  }, [layout]);

  useEffect(() => { onConnectedChange?.(phase !== 'idle', sessionLocal); }, [phase, sessionLocal, onConnectedChange]);
  useEffect(() => { onDockChange?.(visible && layout === 'dock' && !fullscreen); }, [visible, layout, fullscreen, onDockChange]);
  // Tryb automatyczny: start powłoki zaraz po utworzeniu terminala, a po gotowości — udostępnienie agentowi tej rozmowy.
  const autoStarted = useRef(false);
  const autoShared = useRef(false);
  useEffect(() => {
    if (!duplicateConnection || autoStarted.current || !terminalRef.current || phase !== 'idle') return;
    autoStarted.current = true;
    void connect();
  });
  useEffect(() => {
    if (!autoStart || autoStarted.current || !terminalRef.current || phase !== 'idle') return;
    autoStarted.current = true;
    setLocalChoice(autoStart);
    void startLocal(autoStart);
  });
  useEffect(() => {
    if (!autoStart || autoShared.current || !shellReady || sharedConversation) return;
    autoShared.current = true;
    void share();
  }, [autoStart, shellReady, sharedConversation]);

  useEffect(() => {
    if (!visible) return;
    let current = true;
    setProjectAliases([]);
    void api.listSshProfiles().then(rows => { if (current) setProfiles(rows); })
      .catch(error => { if (current) setStatus(String(error)); });
    if (projectFolder.trim()) {
      void api.listProjectMemory(projectFolder).then(rows => {
        if (current) setProjectAliases(rows.filter(entry => entry.kind === 'ssh'));
      }).catch(() => {});
    }
    return () => { current = false; };
  }, [visible, projectFolder]);

  function selectProfile(selection: string) {
    setProfileSelection(selection);
    setLocalChoice(selection.startsWith('local:') ? selection.slice(6) : '');
    if (selection.startsWith('local:')) return;
    const profile = profiles.find(profile => 'profile:' + profile.id === selection);
    const alias = aliases.find(alias => 'project:' + alias.id === selection);
    if (profile || alias) {
      setTarget(profile?.target ?? alias!.title);
      const identity = profile?.identity_file ?? '';
      setIdentityFile(identity);
      setLogin(profile && (profile.password || profile.password_present) ? 'password' : identity ? 'key' : 'auto');
      setUsername(profile?.username ?? '');
      setPort(profile?.port ?? null);
      setHostKey(profile?.host_key ?? '');
    }
  }

  function startDrag(event: PointerEvent<HTMLDivElement>) {
    if (layout !== 'window' || fullscreen || event.button !== 0 || (event.target as HTMLElement).closest('button')) return;
    const panel = panelRef.current!.getBoundingClientRect();
    drag.current = { x: event.clientX - panel.left, y: event.clientY - panel.top };
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function moveDrag(event: PointerEvent<HTMLDivElement>) {
    if (!drag.current) return;
    const panel = panelRef.current!;
    setPosition({
      x: Math.max(0, Math.min(window.innerWidth - panel.offsetWidth, event.clientX - drag.current.x)),
      y: Math.max(document.querySelector('.app')?.getBoundingClientRect().top ?? 0, Math.min(window.innerHeight - panel.offsetHeight, event.clientY - drag.current.y)),
    });
  }

  async function share(confirmTakeover = false): Promise<boolean> {
    const session = sessionRef.current;
    if (!session || !shellReady || sharing) return false;
    setSharing(true);
    try {
      const destination = sharedConversation ? null : conversation;
      await invoke('ssh_terminal_share', { id: session.id, conversationId: destination, confirmTakeover });
      if (sessionRef.current === session) {
        setSharedConversation(destination);
        setStatus(destination ? tr('ssh_terminal.sesja_dostepna_dla_agenta_tej') : tr('ssh_terminal.klawiatura_aktywna'));
        if (destination) onShared(layout !== 'window' || fullscreen);
      }
      return true;
    } catch (error) {
      if (String(error).includes('[SSH_TAKEOVER_CONFIRM]') && sharedConversation) setTakeover({ id: session.id, owner: sharedConversation });
      else setStatus(String(error));
      return false;
    } finally {
      setSharing(false);
    }
  }

  /** Przejęcie klawiatury bez klikania przycisku: tylko gdy sesja jest udostępniona i gotowa; znak, który je wywołał, trafia do powłoki po przejęciu. */
  async function takeKeyboard(typed?: string, confirmed = false) {
    const session = sessionRef.current;
    if (!sharedConversation || sharing || phase !== 'open' || !session) return;
    if (takeover) return;
    if (agentBusy && !confirmed) { setTakeover({ id: session.id, owner: sharedConversation }); return; }
    if (!(await share(confirmed))) return;
    if (typed && sessionRef.current === session) await invoke('ssh_terminal_input', { id: session.id, data: typed }).catch(() => setStatus(tr('ssh_terminal.terminal_nie_przyjal_danych')));
  }
  takeOverRef.current = typed => { void takeKeyboard(typed); };

  async function connect(event?: FormEvent<HTMLFormElement>) {
    event?.preventDefault();
    if (localChoice) { await startLocal(); return; }
    if (!target.trim()) return;
    const destination = (password || (keyMode && username.trim())) ? username.trim() + '@' + target.trim() : target.trim();
    connectedPreset.current = { target, login, identityFile, username, hostKey, port, profileSelection };
    await begin(destination, '', tr('ssh_terminal.uruchamiam_klienta_ssh'), (id, cols, rows, output) => invoke<void>('ssh_terminal_start', {
      id, conversationId: conversation, profileId: profileSelection.startsWith('profile:') ? profileSelection.slice(8) : null, target: destination, password,
      hostKey: hostKey.trim() || null, identityFile: keyMode ? identityFile.trim() || null : null, manualOnly, port, cols, rows, output,
    }));
  }

  async function startLocal(choice?: string) {
    const shell = choice ?? localChoice;
    if (!shell) return;
    const name = localShellNames[shell] ?? shell;
    await begin('lokalny ' + name, shell, tr('ssh_terminal.uruchamiam_powloke') + name + '…', (id, cols, rows, output) =>
      invoke<void>('local_terminal_start', { id, conversationId: conversation, shell, cols, rows, output }));
  }

  async function begin(destination: string, localShell: string, starting: string, start: (id: string, cols: number, rows: number, output: Channel<TerminalEvent>) => Promise<void>) {
    const terminal = terminalRef.current;
    if (!terminal || sessionRef.current) return;

    terminal.reset();
    terminal.clear();
    // ConPTY may request a cursor position before the start call resolves.
    terminal.options.disableStdin = false;
    setShellReady(false);
    setSessionLocal(localShell);
    setPhase('connecting');
    setStatus(starting);
    const id = crypto.randomUUID();
    const output = new Channel<TerminalEvent>();
    output.onmessage = event => {
      if (sessionRef.current?.id !== id) return;
      if (event.type === 'output') {
        terminal.write(Uint8Array.from(event.bytes));
      } else if (event.type === 'ready') {
        setShellReady(true);
        setStatus(localShell ? tr('ssh_terminal.powloka_gotowa') : tr('ssh_terminal.zalogowano_do_powloki_ssh'));
      } else {
        sessionRef.current = null;
        setShellReady(false);
        setSharedConversation(null);
        terminal.options.disableStdin = true;
        setPhase('idle');
        const ended = localShell ? tr('ssh_terminal.powloka_zakonczona') : tr('ssh_terminal.sesja_ssh_zakonczona');
        setStatus(event.code === null ? ended : ended + tr('ssh_terminal.kod_wyjscia') + event.code + '.');
      }
    };
    const ready = start(id, terminal.cols, terminal.rows, output);
    sessionRef.current = { id, ready, output };
    setConnectedTarget(destination);
    try {
      await ready;
      if (sessionRef.current?.id === id) {
        setPhase('open');
        setStatus(tr('ssh_terminal.klawiatura_aktywna'));
        terminal.options.disableStdin = false;
      }
    } catch (error) {
      if (sessionRef.current?.id === id) {
        sessionRef.current = null;
        terminal.options.disableStdin = true;
        setPhase('idle');
        setStatus(String(error));
      }
    }
  }

  async function stop() {
    const session = sessionRef.current;
    if (!session) return;
    setPhase('closing');
    if (terminalRef.current) terminalRef.current.options.disableStdin = true;
    try {
      await disconnect(session.id);
    } catch (error) {
      if (sessionRef.current === session) {
        setPhase('open');
        setStatus(String(error));
        if (terminalRef.current) terminalRef.current.options.disableStdin = false;
      }
    }
  }

  async function copySelection() {
    const selection = terminalRef.current?.getSelection();
    if (!selection) { setStatus(tr('ssh_terminal.zaznacz_fragment_tekstu_w_terminalu')); return; }
    try {
      await navigator.clipboard.writeText(selection);
      setStatus(tr('ssh_terminal.zaznaczenie_skopiowane'));
    } catch {
      setStatus(tr('ssh_terminal.nie_mozna_zapisac_zaznaczenia_w'));
    }
  }

  async function paste() {
    const terminal = terminalRef.current;
    if (!terminal || !sessionRef.current || terminal.options.disableStdin || sharedRef.current) { setStatus(tr('ssh_terminal.wklejanie_dziala_w_aktywnej_sesji')); return; }
    try {
      const text = await navigator.clipboard.readText();
      if (text) terminal.paste(text); // bracketed paste: powłoka nie wykona wklejonych linii od razu
      terminal.focus();
    } catch {
      setStatus(tr('ssh_terminal.brak_dostepu_do_schowka_wklej'));
    }
  }
  const copySelectionRef = useRef(copySelection); copySelectionRef.current = copySelection;
  const pasteRef = useRef(paste); pasteRef.current = paste;

  function toggleMaximized() {
    if (fullscreen) return;
    setLayout(current => current === 'maximized' ? 'window' : 'maximized');
    setPosition(null);
  }

  function toggleDock() {
    if (fullscreen) return;
    setLayout(current => current === 'dock' ? 'window' : 'dock');
    setPosition(null);
  }

  async function toggleFullscreen() {
    try {
      if (document.fullscreenElement) await document.exitFullscreen();
      else await panelRef.current?.requestFullscreen();
    } catch {
      setLayout('maximized');
      setStatus(tr('ssh_terminal.pelny_ekran_jest_niedostepny_w'));
    }
    requestAnimationFrame(() => terminalRef.current?.focus());
  }

  function zoom(delta: number) { setFontSize(current => Math.min(24, Math.max(10, current + delta))); }

  async function pickIdentity() {
    try {
      const path = await invoke<string | null>('ssh_pick_identity_file');
      if (path) { setProfileSelection(''); setIdentityFile(path); }
    } catch (error) { setStatus(String(error)); }
  }

  const connected = phase !== 'idle';
  const windowStyle = fullscreen || layout === 'maximized' || layout === 'dock' ? undefined : {
    ...(position ? { left: position.x, top: position.y, transform: 'none' } : {}),
    ...(prefsRef.current.width ? { width: prefsRef.current.width } : {}),
    ...(prefsRef.current.height ? { height: prefsRef.current.height } : {}),
  };
  const statusText = sharedConversation
    ? sharedConversation === conversation ? tr('ssh_terminal.udostepniono_agentowi_tej_rozmowy_klawiatura') : tr('ssh_terminal.udostepniono_innej_rozmowie')
    : status;

  return <><section ref={panelRef} className={`modal ssh-terminal-dialog ssh-layout-${fullscreen ? 'fullscreen' : layout}${connected ? ' ssh-connected' : ''}`}
    aria-label={manualOnly ? tr('ssh_terminal.manual_copy') : local ? tr('ssh_terminal.interaktywny_terminal_lokalny') : tr('ssh_terminal.interaktywny_terminal')} role="dialog" hidden={!visible} style={windowStyle}>
    {!fullscreen && layout === 'dock' && <TerminalSplitter/>}
    <div className="ssh-terminal-title" onPointerDown={startDrag} onPointerMove={moveDrag}
      onLostPointerCapture={() => { drag.current = null; }} onDoubleClick={event => { if (!(event.target as HTMLElement).closest('button')) toggleMaximized(); }}>
      <h2>{local ? <SquareTerminal size={17}/> : <TerminalIcon size={17}/>}{local ? <span className="ssh-title-target">{tr('ssh_terminal.terminal_lokalny', { localName })}</span> : connected && connectedTarget ? <span className="ssh-title-target" title={connectedTarget}>{connectedTarget}</span> : tr('ssh_terminal.terminal')}
        {connected && <span className={`ssh-state ${shellReady ? 'ok' : ''}`}>{phase === 'connecting' ? (local ? tr('ssh_terminal.uruchamianie') : tr('ssh_terminal.laczenie')) : phase === 'closing' ? (local ? tr('ssh_terminal.zamykanie') : tr('ssh_terminal.rozlaczanie')) : shellReady ? (local ? 'gotowa' : 'zalogowano') : tr('ssh_terminal.polaczono')}</span>}</h2>
      <div className="ssh-toolbar" role="toolbar" aria-label={tr('ssh_terminal.narzedzia_terminala')}>
        <button type="button" className="icon-button" title={tr('ssh_terminal.mniejsza_czcionka')} aria-label={tr('ssh_terminal.mniejsza_czcionka')} disabled={fontSize <= 10} onClick={() => zoom(-1)}><Minus size={15}/></button>
        <span className="ssh-font-size" aria-live="polite">{fontSize}px</span>
        <button type="button" className="icon-button" title={tr('ssh_terminal.wieksza_czcionka')} aria-label={tr('ssh_terminal.wieksza_czcionka')} disabled={fontSize >= 24} onClick={() => zoom(1)}><Plus size={15}/></button>
        <span className="ssh-toolbar-gap"/>
        <button type="button" className="icon-button" title={tr('ssh_terminal.kopiuj_zaznaczenie_ctrl_shift_c')} aria-label={tr('ssh_terminal.kopiuj_zaznaczenie')} onClick={() => { void copySelection(); }}><Copy size={15}/></button>
        <button type="button" className="icon-button" title={tr('ssh_terminal.wklej_ctrl_shift_v')} aria-label={tr('ssh_terminal.wklej')} disabled={phase !== 'open' || !!sharedConversation} onClick={() => { void paste(); }}><ClipboardPaste size={15}/></button>
        <span className="ssh-toolbar-gap"/>
        {!fullscreen && !manualOnly && <button type="button" className={`icon-button${layout === 'dock' ? ' active' : ''}`} title={layout === 'dock' ? tr('ssh_terminal.odepnij_do_okna') : tr('ssh_terminal.przypnij_z_prawej_obok_rozmowy')} aria-label={layout === 'dock' ? tr('ssh_terminal.odepnij_terminal') : tr('ssh_terminal.przypnij_terminal_z_prawej')} aria-pressed={layout === 'dock'} onClick={toggleDock}><PanelRight size={15}/></button>}
        {!fullscreen && <button type="button" className="icon-button" title={layout === 'maximized' ? tr('ssh_terminal.przywroc_okno') : tr('ssh_terminal.maksymalizuj_dwuklik_na_pasku')} aria-label={layout === 'maximized' ? tr('ssh_terminal.przywroc_okno') : tr('ssh_terminal.maksymalizuj')} onClick={toggleMaximized}>{layout === 'maximized' ? <Minimize2 size={15}/> : <Maximize2 size={15}/>}</button>}
        <button type="button" className="icon-button" title={fullscreen ? tr('ssh_terminal.zakoncz_pelny_ekran_esc') : tr('ssh_terminal.pelny_ekran')} aria-label={fullscreen ? tr('ssh_terminal.zakoncz_pelny_ekran') : tr('ssh_terminal.pelny_ekran')} onClick={() => { void toggleFullscreen(); }}>{fullscreen ? <Minimize size={15}/> : <Maximize size={15}/>}</button>
        {connected && <button type="button" className="icon-button" title={local ? tr('ssh_terminal.zamknij_powloke') : tr('ssh_terminal.rozlacz')} aria-label={local ? tr('ssh_terminal.zamknij_powloke') : tr('ssh_terminal.rozlacz')} disabled={phase !== 'open'} onClick={() => { void stop(); }}><Unplug size={15}/></button>}
        {!fullscreen && <button type="button" className="icon-button" title={tr('ssh_terminal.ukryj_terminal_sesja_dziala_dalej')} aria-label={tr('ssh_terminal.ukryj_terminal')} onClick={hide}><X size={16}/></button>}
      </div>
    </div>
    {!connected && <>
    <form className="ssh-connect" onSubmit={event => { void connect(event); }}>
      <label className="field ssh-profile-picker"><span>{tr('ssh_terminal.sesja_terminala')}</span>
        <select value={localChoice ? 'local:' + localChoice : hasSelectedProfile ? profileSelection : ''} onChange={event => selectProfile(event.target.value)}>
          <optgroup label={tr('ssh_terminal.ten_komputer')}>{localShells.map(shell =>
            <option key={shell} value={'local:' + shell}>{tr('ssh_terminal.terminal_lokalny_2', { value: localShellNames[shell] })}</option>)}</optgroup>
          <optgroup label="SSH"><option value="">{tr('ssh_terminal.wpis_reczny')}</option></optgroup>
          {groups.map(group => <optgroup key={group.name} label={group.name}>{group.profiles.map(profile =>
            <option key={profile.id} value={'profile:' + profile.id}>{profile.name}</option>)}</optgroup>)}
          {aliases.length > 0 && <optgroup label={tr('ssh_terminal.pamiec_biezacego_projektu')}>{aliases.map(alias =>
            <option key={alias.id} value={'project:' + alias.id}>{alias.title}</option>)}</optgroup>}
        </select>
      </label>
      {!localChoice && <>
      <label className="field"><span>{password || keyMode ? tr('ssh_terminal.host_lub_alias_ssh') : tr('ssh_terminal.alias_ssh_lub_uzytkownik_host')}</span>
        <input ref={inputRef} required value={target} maxLength={253}
          onChange={event => { setProfileSelection(''); setTarget(event.target.value); }} placeholder={tr('ssh_terminal.np_linux_dev')}/>
      </label>
      <label className="field ssh-port"><span>{tr('ssh_terminal.port_ssh')}</span>
        <input type="number" min={1} max={65535} value={port ?? ''} placeholder="z OpenSSH"
          onChange={event => { setProfileSelection(''); setPort(event.target.value ? Number(event.target.value) : null); }}/>
      </label>
      <label className="field"><span>{tr('ssh_terminal.logowanie')}</span>
        <select value={login} onChange={event => { setProfileSelection(''); setLogin(event.target.value as Login); }}>
          <option value="auto">{tr('ssh_terminal.konfiguracja_openssh')}</option><option value="password">{tr('ssh_terminal.uzytkownik_i_haslo')}</option><option value="key">{tr('ssh_terminal.klucz_prywatny_plik')}</option>
        </select>
      </label>
      {(password || keyMode) && <label className="field"><span>{keyMode ? tr('ssh_terminal.uzytkownik_ssh_opcjonalnie') : tr('ssh_terminal.uzytkownik_ssh')}</span>
        <input required={password} value={username} pattern="[A-Za-z0-9_][A-Za-z0-9_.-]*"
          onChange={event => { setProfileSelection(''); setUsername(event.target.value); }} />
      </label>}
      {keyMode && <div className="field ssh-identity"><span>{tr('ssh_terminal.sciezka_do_klucza_prywatnego')}</span>
        <div className="ssh-identity-row">
          <input required value={identityFile} spellCheck={false} placeholder={tr('ssh_terminal.home_uzytkownik_ssh_id_ed25519')}
            onChange={event => { setProfileSelection(''); setIdentityFile(event.target.value); }}/>
          <button type="button" className="button secondary" onClick={() => { void pickIdentity(); }}>{tr('ssh_terminal.wybierz_plik')}</button>
        </div>
      </div>}
      </>}
      <button className="button primary">{localChoice ? <SquareTerminal size={15}/> : <Plug size={15}/>}{localChoice ? tr('ssh_terminal.uruchom_powloke') + localName : tr('ssh_terminal.polacz')}</button>
      {!localChoice && <details className="ssh-host-key"><summary>{tr('ssh_terminal.weryfikacja_nowego_hosta')}</summary>
        <label className="field"><span>{tr('ssh_terminal.zweryfikowany_publiczny_klucz_hosta_opcjonalnie')}</span>
          <input value={hostKey} maxLength={8250} onChange={event => { setProfileSelection(''); setHostKey(event.target.value); }} placeholder="ssh-ed25519 AAAA…"/>
        </label>
        <small className="muted">{tr('ssh_terminal.bez_klucza_pierwsze_polaczenie_zapamieta')}</small>
      </details>}
    </form>
    {profiles.some(profile => 'profile:' + profile.id === profileSelection && profile.password_present) && <p className="muted ssh-terminal-hint">{tr('ssh_terminal.zapisane_haslo_zostanie_przekazane_do')}</p>}
    {localChoice ? <p className="muted ssh-terminal-hint">{tr('ssh_terminal.powloka_startuje_w_folderze_roboczym')}</p> : <p className="muted ssh-terminal-hint">{tr('ssh_terminal.sesja_nalezy_do_tej_rozmowy')}</p>}
    </>}
    <div className="ssh-terminal-screen" ref={screenRef} onMouseDown={() => terminalRef.current?.focus()}
      onClick={() => { if (!terminalRef.current?.hasSelection()) takeOverRef.current(); }}/>
    <div className="ssh-statusbar">
      <span className="muted" role="status">{statusText}</span>
      <span className="ssh-dimensions" title={tr('ssh_terminal.rozmiar_terminala_kolumny_wiersze')}>{dimensions}</span>
      {shellReady && !local && !manualOnly && onDuplicate && <button type="button" className="button secondary small" onClick={() => { if (connectedPreset.current) onDuplicate(connectedPreset.current); }}><Copy size={14}/>{tr('ssh_terminal.duplicate')}</button>}
      {manualOnly && <span className="muted">{tr('ssh_terminal.manual_note')}</span>}
      {shellReady && !manualOnly && <button type="button" className="button primary small" disabled={sharing || phase !== 'open'}
        title={sharedConversation ? undefined : tr('ssh_terminal.share_hint')} onClick={() => { if (sharedConversation) void takeKeyboard(); else void share(); }}>{sharedConversation ? tr('ssh_terminal.przejmij_klawiature') : tr('ssh_terminal.udostepnij_agentowi')}</button>}
    </div>
  </section>{takeover && visible && createPortal(<div className="modal-backdrop" style={{ zIndex: 10000 }}><section className="modal" role="alertdialog" aria-modal="true" aria-labelledby="ssh-takeover-title" aria-describedby="ssh-takeover-note" onKeyDown={event => {
    if (event.key === 'Escape') { event.preventDefault(); setTakeover(null); }
    if (event.key === 'Tab') { event.preventDefault(); const buttons = event.currentTarget.querySelectorAll('button'); const index = Array.from(buttons).indexOf(document.activeElement as HTMLButtonElement); buttons[(index + 1) % buttons.length]?.focus(); }
  }}><h2 id="ssh-takeover-title">{tr('ssh_terminal.takeover_title')}</h2><p id="ssh-takeover-note">{tr('ssh_terminal.takeover_note')}</p><div className="form-row ssh-takeover-actions"><button ref={cancelTakeover} className="button secondary" onClick={() => setTakeover(null)}>{tr('ssh_terminal.takeover_cancel')}</button><button className="button primary" onClick={() => {
    const pending = takeover; setTakeover(null);
    if (sessionRef.current?.id === pending.id && sharedConversation === pending.owner && phase === 'open') void share(true);
  }}>{tr('ssh_terminal.takeover_confirm')}</button></div></section></div>, document.body)}</>;
}
