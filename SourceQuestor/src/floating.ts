// Pływające okna (Zadania AI, Materiały): przeciąganie za nagłówek i utrzymanie okna w granicach ekranu.
import { useEffect, useRef, useState, type PointerEvent, type RefObject } from 'react';
import { tr } from './i18n';

export function useFloatingWindow<T extends HTMLElement>(panelRef: RefObject<T | null>) {
  const drag = useRef<{ x: number; y: number } | null>(null);
  const [position, setPosition] = useState<{ x: number; y: number } | null>(null);
  function clamp(x: number, y: number) {
    const rect = panelRef.current!.getBoundingClientRect();
    const top = (document.querySelector('.app')?.getBoundingClientRect().top ?? 0) + 8;
    return { x: Math.max(8, Math.min(x, window.innerWidth - rect.width - 8)), y: Math.max(top, Math.min(y, window.innerHeight - rect.height - 8)) };
  }
  useEffect(() => {
    const panel = panelRef.current;
    if (!panel) return;
    const keepVisible = () => setPosition(current => {
      if (!current) return current;
      const next = clamp(current.x, current.y);
      return next.x === current.x && next.y === current.y ? current : next;
    });
    const observer = new ResizeObserver(keepVisible);
    observer.observe(panel);
    window.addEventListener('resize', keepVisible);
    return () => { observer.disconnect(); window.removeEventListener('resize', keepVisible); };
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const handle = {
    title: tr('floating.przeciagnij_aby_przeniesc_okno'),
    onPointerDown(event: PointerEvent<HTMLElement>) {
      if (event.button !== 0 || (event.target as HTMLElement).closest('button')) return;
      const rect = panelRef.current!.getBoundingClientRect();
      drag.current = { x: event.clientX - rect.left, y: event.clientY - rect.top };
      event.preventDefault();
      event.currentTarget.setPointerCapture(event.pointerId);
    },
    onPointerMove(event: PointerEvent<HTMLElement>) { if (drag.current) setPosition(clamp(event.clientX - drag.current.x, event.clientY - drag.current.y)); },
    onPointerUp() { drag.current = null; },
    onLostPointerCapture() { drag.current = null; },
  };
  const style = position ? { left: position.x, top: position.y, right: 'auto' } : undefined;
  return { handle, style };
}
