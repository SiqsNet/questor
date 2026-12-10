// Lista rozmów w panelu bocznym: sekcja przypiętych, foldery (jeden poziom) i rozmowy bez folderu.
// Rozmowę przeciągasz myszą (zdarzenia pointer, bez HTML5 drag and drop) w obrębie sekcji albo do innej sekcji.
// Upuszczenie na nagłówek folderu dokłada rozmowę na koniec folderu, także zwiniętego. Sekcja „Przypięte” jest widoczna,
// gdy coś jest przypięte (pierwsze przypięcie z menu rozmowy): pojawianie się jej w trakcie przeciągania przesuwałoby listę.
import { useEffect, useRef, useState, type ReactNode, type PointerEvent as ReactPointerEvent } from 'react';
import { ChevronDown, ChevronRight, Folder, FolderOpen, Pencil, Pin, Trash2 } from 'lucide-react';
import type { Conversation, ConversationFolder } from './types';
import { tr } from './i18n';

/** Sekcja docelowa: przypięte, folder albo „bez folderu”. */
export type Section = { kind: 'pinned' } | { kind: 'folder'; id: string } | { kind: 'none' };
const key = (section: Section) => section.kind === 'folder' ? 'folder:' + section.id : section.kind;
const parse = (value: string): Section => value.startsWith('folder:') ? { kind: 'folder', id: value.slice(7) } : value === 'pinned' ? { kind: 'pinned' } : { kind: 'none' };

/** Rozmowy sekcji w kolejności wyświetlania (lista wejściowa jest już posortowana). */
function sectionItems(conversations: Conversation[], section: Section, folders: ConversationFolder[]) {
  const known = new Set(folders.map(folder => folder.id));
  return conversations.filter(item => section.kind === 'pinned' ? item.pinned
    : section.kind === 'folder' ? !item.pinned && item.folder_id === section.id
    : !item.pinned && (!item.folder_id || !known.has(item.folder_id)));
}

type Drop = { section: string; before: string | null };
type Props = {
  conversations: Conversation[];
  folders: ConversationFolder[];
  /** Wyszukiwanie albo archiwum: płaska lista bez przeciągania. */
  flat: boolean;
  renderRow: (conversation: Conversation) => ReactNode;
  move: (conversationId: string, section: Section, order: string[]) => void;
  toggleFolder: (folder: ConversationFolder) => void;
  renameFolder: (folder: ConversationFolder) => void;
  deleteFolder: (folder: ConversationFolder) => void;
};

export function ConversationList({ conversations, folders, flat, renderRow, move, toggleFolder, renameFolder, deleteFolder }: Props) {
  const [dragging, setDragging] = useState<string | null>(null);
  const [drop, setDrop] = useState<Drop | null>(null);
  const [ghost, setGhost] = useState<{ x: number; y: number; title: string } | null>(null);
  const pending = useRef<{ id: string; x: number; y: number; title: string } | null>(null);
  const suppressClick = useRef(false);
  const dropRef = useRef<Drop | null>(null);
  dropRef.current = drop;
  const latest = useRef({ conversations, folders, move });
  latest.current = { conversations, folders, move };

  useEffect(() => {
    function target(x: number, y: number): Drop | null {
      const element = document.elementFromPoint(x, y) as HTMLElement | null;
      const row = element?.closest<HTMLElement>('[data-conversation-id]');
      const section = element?.closest<HTMLElement>('[data-section]');
      if (!section) return null;
      const name = section.dataset.section!;
      if (row && row.dataset.conversationId !== pending.current?.id) {
        const box = row.getBoundingClientRect();
        if (y < box.top + box.height / 2) return { section: name, before: row.dataset.conversationId! };
        const next = row.nextElementSibling as HTMLElement | null;
        return { section: name, before: next?.dataset.conversationId ?? null };
      }
      if (row) return dropRef.current;
      return { section: name, before: null };
    }
    function onMove(event: PointerEvent) {
      const start = pending.current;
      if (!start) return;
      if (!dragging && Math.hypot(event.clientX - start.x, event.clientY - start.y) < 6) return;
      if (!dragging) setDragging(start.id);
      setGhost({ x: event.clientX, y: event.clientY, title: start.title });
      setDrop(target(event.clientX, event.clientY));
    }
    function onUp() {
      const start = pending.current;
      pending.current = null;
      if (!start || !dragging) return;
      suppressClick.current = true;
      setTimeout(() => { suppressClick.current = false; }, 0);
      const chosen = dropRef.current;
      setDragging(null); setDrop(null); setGhost(null);
      if (!chosen) return;
      const section = parse(chosen.section);
      const { conversations: all, folders: list, move: commit } = latest.current;
      const order = sectionItems(all, section, list).map(item => item.id).filter(id => id !== start.id);
      const index = chosen.before ? order.indexOf(chosen.before) : -1;
      order.splice(index < 0 ? order.length : index, 0, start.id);
      commit(start.id, section, order);
    }
    function onKey(event: KeyboardEvent) { if (event.key === 'Escape' && pending.current) { pending.current = null; setDragging(null); setDrop(null); setGhost(null); } }
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('keydown', onKey);
    return () => { window.removeEventListener('pointermove', onMove); window.removeEventListener('pointerup', onUp); window.removeEventListener('keydown', onKey); };
  }, [dragging]);

  function grab(conversation: Conversation) {
    return (event: ReactPointerEvent<HTMLDivElement>) => {
      if (flat || event.button !== 0 || (event.target as HTMLElement).closest('.item-menu-container')) return;
      pending.current = { id: conversation.id, x: event.clientX, y: event.clientY, title: conversation.title };
    };
  }
  const row = (conversation: Conversation, section: string) => <div key={conversation.id} data-conversation-id={conversation.id}
    className={'conversation-drag' + (dragging === conversation.id ? ' dragging' : '') + (drop?.section === section && drop.before === conversation.id ? ' drop-before' : '')}
    onPointerDown={grab(conversation)} onClickCapture={event => { if (suppressClick.current) { event.preventDefault(); event.stopPropagation(); } }}>
    {renderRow(conversation)}
  </div>;
  const tail = (section: string) => drop?.section === section && drop.before === null && dragging ? <div className="conversation-drop-tail"/> : null;

  if (flat) return <>{conversations.map(conversation => <div key={conversation.id}>{renderRow(conversation)}</div>)}</>;
  const pinned = sectionItems(conversations, { kind: 'pinned' }, folders);
  const loose = sectionItems(conversations, { kind: 'none' }, folders);
  return <div className={'conversation-sections' + (dragging ? ' is-dragging' : '')}>
    {pinned.length > 0 && <div className={'conversation-section' + (drop?.section === 'pinned' ? ' drop-into' : '')} data-section="pinned" aria-label={tr('conversation_list.przypiete_rozmowy')}>
      <div className="conversation-section-title"><Pin size={11}/>{tr('conversation_list.przypiete')}</div>
      {pinned.map(item => row(item, 'pinned'))}{tail('pinned')}
    </div>}
    {folders.map(folder => {
      const name = key({ kind: 'folder', id: folder.id });
      const items = sectionItems(conversations, { kind: 'folder', id: folder.id }, folders);
      return <div key={folder.id} className={'conversation-section conversation-folder' + (drop?.section === name ? ' drop-into' : '')} data-section={name} aria-label={tr('conversation_list.folder') + folder.name}>
        <div className="conversation-folder-head">
          <button type="button" className="conversation-folder-toggle" aria-expanded={!folder.collapsed} onClick={() => toggleFolder(folder)}>
            {folder.collapsed ? <ChevronRight size={13}/> : <ChevronDown size={13}/>}{folder.collapsed ? <Folder size={14}/> : <FolderOpen size={14}/>}
            <span>{folder.name}</span><small>{items.length}</small>
          </button>
          <span className="conversation-folder-actions">
            <button type="button" className="icon-button" aria-label={tr('conversation_list.zmien_nazwe_folderu') + folder.name} title={tr('conversation_list.zmien_nazwe')} onClick={() => renameFolder(folder)}><Pencil size={12}/></button>
            <button type="button" className="icon-button" aria-label={tr('conversation_list.usun_folder') + folder.name} title={tr('conversation_list.usun_folder_rozmowy_zostaja')} onClick={() => deleteFolder(folder)}><Trash2 size={12}/></button>
          </span>
        </div>
        {!folder.collapsed && <div className="conversation-folder-items">{items.map(item => row(item, name))}{tail(name)}{!items.length && <div className="conversation-drop-hint">{tr('conversation_list.przeciagnij_tu_rozmowy')}</div>}</div>}
      </div>;
    })}
    <div className={'conversation-section conversation-loose' + (drop?.section === 'none' ? ' drop-into' : '')} data-section="none" aria-label={tr('conversation_list.rozmowy_bez_folderu')}>
      {(pinned.length > 0 || folders.length > 0) && <div className="conversation-section-title">{tr('conversation_list.bez_folderu')}</div>}
      {loose.map(item => row(item, 'none'))}{tail('none')}
    </div>
    {ghost && dragging && <div className="conversation-ghost" style={{ left: ghost.x + 12, top: ghost.y + 6 }}>{ghost.title}</div>}
  </div>;
}
