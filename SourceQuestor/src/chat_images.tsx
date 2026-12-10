// Obrazy w czacie: wklejanie (Ctrl+V) i upuszczanie plików, miniatury w polu wiadomości oraz podgląd w historii.
// Backend: src-tauri/src/images.rs (walidacja, SQLite, OpenAI/OpenRouter natywnie, OCR Windows dla AI Proxy).
import { useEffect, useState } from 'react';
import { ImageIcon, X } from 'lucide-react';
import { api } from './api';
import type { ChatImage, ChatProvider, MessageImage } from './types';
import { tr } from './i18n';

export const MAX_IMAGES = 6;
const MAX_SIDE = 2560;
const KEEP_ORIGINAL_BYTES = 3.5 * 1024 * 1024;
// ~3,7 MB → Base64 < 5 MB (limit obrazu u Anthropic przez OpenRouter).
const MAX_BYTES = 3.7 * 1024 * 1024;
const ACCEPTED = ['image/png', 'image/jpeg', 'image/webp', 'image/gif'];

function blobToBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => { const value = String(reader.result ?? ''); resolve(value.slice(value.indexOf(',') + 1)); };
    reader.onerror = () => reject(new Error(tr('chat_images.nie_mozna_odczytac_obrazu')));
    reader.readAsDataURL(blob);
  });
}

function canvasBlob(canvas: HTMLCanvasElement, type: string, quality?: number): Promise<Blob> {
  return new Promise((resolve, reject) => canvas.toBlob(blob => blob ? resolve(blob) : reject(new Error(tr('chat_images.nie_mozna_przetworzyc_obrazu'))), type, quality));
}

/** Zmniejsza zrzut do MAX_SIDE px i limitu rozmiaru; mały PNG/JPEG/WebP zostaje bez zmian. */
export async function prepareImage(file: File, fallbackName: string): Promise<ChatImage> {
  if (!file.type.startsWith('image/')) throw new Error(tr('chat_images.to_nie_jest_plik_obrazu'));
  const bitmap = await createImageBitmap(file).catch(() => { throw new Error(tr('chat_images.nie_mozna_odczytac_obrazu_2') + (file.name || fallbackName) + '.'); });
  try {
    const name = (file.name && file.name !== 'image.png' ? file.name : fallbackName).slice(0, 200);
    const scale = Math.min(1, MAX_SIDE / Math.max(bitmap.width, bitmap.height));
    if (scale === 1 && ACCEPTED.includes(file.type) && file.type !== 'image/gif' && file.size <= KEEP_ORIGINAL_BYTES) {
      return { id: crypto.randomUUID(), mime: file.type, data: await blobToBase64(file), width: bitmap.width, height: bitmap.height, name };
    }
    let width = Math.max(1, Math.round(bitmap.width * scale));
    let height = Math.max(1, Math.round(bitmap.height * scale));
    for (let attempt = 0; attempt < 3; attempt++) {
      const canvas = document.createElement('canvas');
      canvas.width = width; canvas.height = height;
      const context = canvas.getContext('2d');
      if (!context) throw new Error(tr('chat_images.nie_mozna_przetworzyc_obrazu'));
      context.drawImage(bitmap, 0, 0, width, height);
      // PNG zachowuje ostry tekst zrzutów; JPEG tylko, gdy PNG jest za duży.
      let blob = await canvasBlob(canvas, 'image/png');
      if (blob.size > KEEP_ORIGINAL_BYTES) blob = await canvasBlob(canvas, 'image/jpeg', 0.9);
      if (blob.size <= MAX_BYTES) return { id: crypto.randomUUID(), mime: blob.type, data: await blobToBase64(blob), width, height, name };
      width = Math.max(1, Math.round(width * 0.7)); height = Math.max(1, Math.round(height * 0.7));
    }
    throw new Error(tr('chat_images.obraz_jest_za_duzy_nawet'));
  } finally { bitmap.close(); }
}

/** Pliki obrazów ze schowka lub przeciągania (pomija tekst i inne typy). */
export function imageFiles(items: DataTransfer | null): File[] {
  if (!items) return [];
  const files = Array.from(items.files ?? []).filter(file => file.type.startsWith('image/'));
  if (files.length) return files;
  return Array.from(items.items ?? []).filter(item => item.kind === 'file' && item.type.startsWith('image/'))
    .map(item => item.getAsFile()).filter((file): file is File => !!file);
}

type Alternative = { provider: ChatProvider; label: string };

export function ImageAttachments({ images, remove, provider, providerName, alternatives, switchProvider, disabled }: {
  images: ChatImage[]; remove: (id: string) => void; provider: ChatProvider; providerName: string;
  alternatives: Alternative[]; switchProvider: (provider: ChatProvider) => void; disabled: boolean;
}) {
  if (!images.length) return null;
  return <div className="image-attachments" aria-label={tr('chat_images.zalaczone_obrazy')}>
    <div className="image-attachment-list">{images.map(image => <figure key={image.id} className="image-attachment" title={`${image.name} · ${image.width}×${image.height}`}>
      <img src={`data:${image.mime};base64,${image.data}`} alt={image.name}/>
      <button type="button" aria-label={tr('chat_images.usun_obraz') + image.name} disabled={disabled} onClick={() => remove(image.id)}><X size={12}/></button>
    </figure>)}</div>
    <p className="image-attachment-hint"><ImageIcon size={13}/>{provider === 'claude'
      ? <span>{tr('chat_images.ai_proxy_nie_przyjmuje_obrazow')}{alternatives.length > 0 && <> {tr('chat_images.aby_model_przeanalizowal_obraz_przelacz')} {alternatives.map(item => <button key={item.provider} type="button" className="button secondary small" disabled={disabled} onClick={() => switchProvider(item.provider)}>{item.label}</button>)}</>}{alternatives.length === 0 && tr('chat_images.do_analizy_obrazu_skonfiguruj_openai')}</span>
      : <span>{tr('chat_images.obrazy_trafia_do_wybrany_model', { length: images.length, MAX_IMAGES, providerName })}</span>}</p>
  </div>;
}

const imageCache = new Map<string, string>();

function StoredImage({ image, open }: { image: MessageImage; open: (src: string, name: string) => void }) {
  const [src, setSrc] = useState(() => imageCache.get(image.id) ?? '');
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (src) return;
    let alive = true;
    api.messageImage(image.id).then(value => { imageCache.set(image.id, value); if (alive) setSrc(value); }).catch(() => { if (alive) setFailed(true); });
    return () => { alive = false; };
  }, [image.id, src]);
  if (failed) return <span className="message-image missing">{tr('chat_images.brak_obrazu')}</span>;
  return <button type="button" className="message-image" title={tr('chat_images.kliknij_aby_powiekszyc', { value: image.name || tr('chat_images.obraz'), width: image.width, height: image.height })} disabled={!src} onClick={() => open(src, image.name)}>
    {src ? <img src={src} alt={image.name || tr('chat_images.obraz')}/> : <span className="muted">{tr('chat_images.wczytywanie')}</span>}
  </button>;
}

export function MessageImages({ images }: { images?: MessageImage[] }) {
  const [preview, setPreview] = useState<{ src: string; name: string } | null>(null);
  useEffect(() => {
    if (!preview) return;
    const close = (event: KeyboardEvent) => { if (event.key === 'Escape') setPreview(null); };
    window.addEventListener('keydown', close);
    return () => window.removeEventListener('keydown', close);
  }, [preview]);
  if (!images?.length) return null;
  return <div className="message-images">
    {images.map(image => <StoredImage key={image.id} image={image} open={(src, name) => setPreview({ src, name })}/>)}
    {preview && <div className="image-preview-backdrop" role="dialog" aria-label={preview.name || tr('chat_images.podglad_obrazu')} onClick={() => setPreview(null)}>
      <img src={preview.src} alt={preview.name || tr('chat_images.podglad_obrazu')}/>
      <button type="button" className="image-preview-close" aria-label={tr('chat_images.zamknij_podglad')} onClick={() => setPreview(null)}><X size={18}/></button>
    </div>}
  </div>;
}
