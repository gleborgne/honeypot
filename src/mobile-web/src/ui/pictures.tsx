// Photos to send. The policy allows no `blob:` address: thumbnails are drawn on a canvas. Large
// photos are scaled down on the phone, to stay under what the PC accepts.

import { useEffect, useRef } from 'react';
import { useWords } from '../i18n/strings';
import type { Picture } from '../state/draft';
import { Icon } from './icons';

export const MAX_PICTURES = 4;
const MAX_BYTES = 4_000_000;
const MAX_SIDE = 2560;
const TYPES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'];

function base64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).replace(/^[^,]*,/, ''));
    reader.onerror = () => reject(reader.error ?? new Error('read'));
    reader.readAsDataURL(blob);
  });
}

async function shrink(file: File): Promise<Blob> {
  const image = await createImageBitmap(file);
  const scale = Math.min(1, MAX_SIDE / Math.max(image.width, image.height));
  const canvas = document.createElement('canvas');
  canvas.width = Math.round(image.width * scale);
  canvas.height = Math.round(image.height * scale);
  canvas.getContext('2d')?.drawImage(image, 0, 0, canvas.width, canvas.height);
  image.close();
  return new Promise((resolve, reject) =>
    canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error('encode'))), 'image/jpeg', 0.85),
  );
}

export async function readPicture(file: File): Promise<Picture> {
  const keep = file.size <= MAX_BYTES && TYPES.includes(file.type);
  const blob = keep ? file : await shrink(file);
  const name = keep ? file.name : file.name.replace(/\.[^.]*$/, '') + '.jpg';
  return { blob, body: { name, media_type: blob.type, data: await base64(blob) } };
}

function Thumbnail({ blob }: { blob: Blob }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let stale = false;
    globalThis.createImageBitmap?.(blob).then((image) => {
      const canvas = ref.current;
      if (stale || !canvas) return;
      const side = Math.min(image.width, image.height);
      canvas.getContext('2d')?.drawImage(image, (image.width - side) / 2, (image.height - side) / 2, side, side, 0, 0, canvas.width, canvas.height);
      image.close();
    }, () => {});
    return () => {
      stale = true;
    };
  }, [blob]);
  return <canvas ref={ref} width={152} height={152} aria-hidden="true" />;
}

/** The pictures of a draft, each with its remove button. */
export function PictureList({ pictures, remove }: { pictures: Picture[]; remove: (index: number) => void }) {
  const { t } = useWords();
  if (pictures.length === 0) return null;
  return (
    <ul className="pictures">
      {pictures.map((picture, index) => (
        <li key={`${picture.body.name}-${index}`}>
          <Thumbnail blob={picture.blob} />
          <button type="button" aria-label={t('write.remove_image', { name: picture.body.name })} onClick={() => remove(index)}>
            <span>
              <Icon name="x" size={14} />
            </span>
          </button>
        </li>
      ))}
    </ul>
  );
}

/** A file input worn as a button. No `capture`: a screenshot is as good as a photo. */
export function PickPictures({ label, className, have, add, children }: {
  label: string;
  className: string;
  have: number;
  add: (pictures: Picture[]) => void;
  children?: string;
}) {
  return (
    <label className={className} aria-disabled={have >= MAX_PICTURES}>
      <Icon name="camera" size={22} />
      {children}
      <input
        type="file"
        className="sr-only"
        accept={TYPES.join(',')}
        multiple
        aria-label={label}
        disabled={have >= MAX_PICTURES}
        onChange={(event) => {
          const files = Array.from(event.target.files ?? []).slice(0, MAX_PICTURES - have);
          event.target.value = '';
          Promise.all(files.map(readPicture)).then(add, (error: unknown) => console.error(error));
        }}
      />
    </label>
  );
}
