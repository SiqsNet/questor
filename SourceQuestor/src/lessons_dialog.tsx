// Okno „Zapisz wnioski”: autor wyniku debaty proponuje lekcje, użytkownik je edytuje i zapisuje w bibliotece (backend: lessons.rs).
import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { BookmarkPlus, LoaderCircle, Plus, Trash2, X } from 'lucide-react';
import { tr } from './i18n';

type Lesson = { title: string; content: string };
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);

/** Okno wniosków: z wyniku debaty (`debateId`) albo z zadania autonomicznego (`taskId`). */
export function LessonsDialog({ debateId, taskId, close, saved }: { debateId?: string; taskId?: string; close: () => void; saved: (count: number) => void }) {
  const [lessons, setLessons] = useState<Lesson[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  useEffect(() => {
    let current = true;
    (taskId ? invoke<Lesson[]>('task_lessons_draft', { taskId }) : invoke<Lesson[]>('debate_lessons_draft', { debateId }))
      .then(items => { if (current) setLessons(items.length ? items : [{ title: '', content: '' }]); })
      .catch(reason => { if (current) { setError(errorText(reason)); setLessons([{ title: '', content: '' }]); } });
    return () => { current = false; };
  }, [debateId, taskId]);
  const update = (index: number, patch: Partial<Lesson>) => setLessons(previous => previous!.map((item, i) => i === index ? { ...item, ...patch } : item));
  async function save() {
    setBusy(true); setError('');
    try { const count = await (taskId ? invoke<number>('task_lessons_save', { taskId, lessons: lessons ?? [] }) : invoke<number>('debate_lessons_save', { debateId, lessons: lessons ?? [] })); saved(count); close(); }
    catch (reason) { setError(errorText(reason)); } finally { setBusy(false); }
  }
  return <div className="modal-backdrop" onMouseDown={event => { if (event.target === event.currentTarget && !busy) close(); }}>
    <section className="modal lessons-dialog" role="dialog" aria-modal="true" aria-label={taskId ? tr('lessons_dialog.zapisz_wnioski_z_zadania') : tr('lessons_dialog.zapisz_wnioski_z_debaty')} onKeyDown={event => { if (event.key === 'Escape' && !busy) close(); }}>
      <div className="section-heading"><h2><BookmarkPlus size={18}/> {taskId ? tr('lessons_dialog.wnioski_z_zadania') : tr('lessons_dialog.wnioski_z_debaty')}</h2><button type="button" className="icon-button" aria-label={tr('lessons_dialog.zamknij')} disabled={busy} onClick={close}><X size={18}/></button></div>
      <p className="muted modal-description">{taskId ? tr('lessons_dialog.wnioski_zadania_trafia') : tr('lessons_dialog.wnioski_trafia_do_biblioteki_jako')}</p>
      {lessons === null ? <p className="muted"><LoaderCircle size={15} className="spin"/> {tr('lessons_dialog.autor_wyniku_przygotowuje_propozycje_wnioskow')}</p> : <>
        <ol className="lessons-list">{lessons.map((lesson, index) => <li key={index}>
          <div className="lessons-row"><input aria-label={tr('lessons_dialog.tytul_wniosku', { value: index + 1 })} placeholder={tr('lessons_dialog.tytul_sytuacja_ktorej_dotyczy_wniosek')} value={lesson.title} onChange={event => update(index, { title: event.target.value })}/>
            <button type="button" className="icon-button" aria-label={tr('lessons_dialog.usun_wniosek', { value: index + 1 })} onClick={() => setLessons(previous => previous!.filter((_, i) => i !== index))}><Trash2 size={14}/></button></div>
          <textarea aria-label={tr('lessons_dialog.tresc_wniosku', { value: index + 1 })} rows={4} value={lesson.content} placeholder={tr('lessons_dialog.sytuacja_co_dziala_czego_unikac')} onChange={event => update(index, { content: event.target.value })}/>
        </li>)}</ol>
        {lessons.length < 10 && <button type="button" className="button secondary small" onClick={() => setLessons(previous => [...previous!, { title: '', content: '' }])}><Plus size={13}/>{tr('lessons_dialog.dodaj_wniosek')}</button>}
      </>}
      {error && <div className="feedback error" role="alert"><span>{error}</span></div>}
      <div className="modal-actions"><button type="button" className="button secondary" disabled={busy} onClick={close}>{tr('lessons_dialog.anuluj')}</button>
        <button type="button" className="button primary" disabled={busy || !lessons?.some(item => item.title.trim() && item.content.trim())} onClick={() => { void save(); }}>{busy && <LoaderCircle className="spin" size={16}/>} {tr('lessons_dialog.zapisz_w_bibliotece')}</button></div>
    </section>
  </div>;
}
