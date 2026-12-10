import { useCallback, useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { BookmarkPlus, Gauge } from 'lucide-react';
import { api } from './api';
import { tr } from './i18n';

type Progress = { step: number; max_steps: number; elapsed_s: number; cost_usd: number; cost_estimated?: boolean };
type TaskEvent = { conversation_id: string | null; kind: string; details?: Partial<Progress> };
const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;

/** Pasek postępu trybu autonomicznego (krok, czas, koszt) oraz szkice wniosków z zadań czekające na decyzję. */
export function AutonomyBanner({ conversationId, enabled, busy, openLessons }: { conversationId: string; enabled: boolean; busy: boolean; openLessons: (taskId: string) => void }) {
  const [progress, setProgress] = useState<Progress | null>(null);
  const [drafts, setDrafts] = useState<string[]>([]);
  const [accepting, setAccepting] = useState(false);
  const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);
  const refreshDrafts = useCallback(() => { void api.taskLessonsPending(conversationId).then(list => setDrafts(list ?? [])).catch(() => {}); }, [conversationId]);
  useEffect(() => { setProgress(null); setNotice(null); refreshDrafts(); }, [conversationId, refreshDrafts]);
  /** „Akceptuj”: zapisuje propozycje wniosków bez otwierania okna (puste wpisy są pomijane); do poprawek służy „Przejrzyj”. */
  async function accept() {
    const task = drafts[0];
    if (!task || accepting) return;
    setAccepting(true); setNotice(null);
    try {
      const lessons = (await api.taskLessonsDraft(task)).filter(item => item.title.trim() && item.content.trim());
      if (!lessons.length) { setNotice({ ok: false, text: tr('autonomy.banner.nothing_to_accept') }); return; }
      const count = await api.taskLessonsSave(task, lessons);
      setNotice({ ok: true, text: tr('autonomy.banner.accepted', { count }) });
      refreshDrafts();
    } catch (error) { setNotice({ ok: false, text: error instanceof Error ? error.message : String(error) }); }
    finally { setAccepting(false); }
  }
  useEffect(() => { if (!busy) setProgress(null); }, [busy]);
  useEffect(() => {
    let disposed = false;
    const offs: (() => void)[] = [];
    void Promise.all([
      listen<TaskEvent>('task_event', ({ payload }) => {
        if (payload.conversation_id !== conversationId) return;
        if (payload.kind === 'autonomy.step' && payload.details) setProgress(payload.details as Progress);
        if (payload.kind === 'lessons.drafted') refreshDrafts();
      }),
      listen('data_changed', refreshDrafts),
    ]).then(list => { if (disposed) list.forEach(off => off()); else offs.push(...list); }).catch(() => {});
    return () => { disposed = true; offs.forEach(off => off()); };
  }, [conversationId, refreshDrafts]);
  return <>
    {enabled && busy && <div className="autonomy-banner" role="status"><Gauge size={14}/>{progress
      ? tr('autonomy.banner.running', { step: progress.step, max: progress.max_steps, time: clock(progress.elapsed_s), cost: `${progress.cost_estimated ? '≈ ' : ''}${progress.cost_usd.toFixed(2)}` })
      : tr('autonomy.banner.starting')}</div>}
    {drafts.length > 0 && <div className="autonomy-banner"><BookmarkPlus size={14}/>{tr('autonomy.banner.lessons')}
      <button type="button" className="button secondary small" onClick={() => openLessons(drafts[0])}>{tr('autonomy.banner.review')}</button>
      <button type="button" className="button primary small" disabled={accepting} onClick={() => { void accept(); }}>{tr('autonomy.banner.accept')}</button>
      <button type="button" className="button secondary small" onClick={() => { void api.taskLessonsDismiss(drafts[0]).then(refreshDrafts).catch(() => {}); }}>{tr('autonomy.banner.dismiss')}</button></div>}
    {notice && <div className="autonomy-banner" role={notice.ok ? 'status' : 'alert'}>{notice.text}</div>}
  </>;
}
