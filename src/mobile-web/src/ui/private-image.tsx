// Pictures of the PC. An `<img src>` cannot carry the key of the phone, so they are read like the
// rest and shown from a `blob:` address, revoked when they leave the screen.

import { useEffect, useState } from 'react';
import { getBlob } from '../api/http';
import { Enlarged } from './enlarged';

/** Reads `url` and gives its local address to `show`; returns what undoes it. */
export function loadPrivate(url: string, show: (local: string) => void): () => void {
  let gone = false;
  let local: string | null = null;
  getBlob(url).then(
    (blob) => {
      if (gone) return;
      local = URL.createObjectURL(blob);
      show(local);
    },
    // The words that describe the picture stay in its place.
    () => {},
  );
  return () => {
    gone = true;
    if (local !== null) URL.revokeObjectURL(local);
  };
}

/** A picture of a message, shown large when tapped. */
export function PrivateImage({ url, name }: { url: string; name: string }) {
  const [local, setLocal] = useState<string | null>(null);
  const [large, setLarge] = useState(false);
  useEffect(() => loadPrivate(url, setLocal), [url]);
  if (local === null) return <span className="meta">{name}</span>;
  return (
    <>
      <button type="button" className="picture-open" onClick={() => setLarge(true)}>
        <img src={local} alt={name} />
      </button>
      {large ? <Enlarged src={local} name={name} onClose={() => setLarge(false)} /> : null}
    </>
  );
}
