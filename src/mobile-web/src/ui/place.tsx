// Where a point was noted, and the words selected there: in a fixed width for code and terminals.

import { Icon } from './icons';

export interface Placed {
  text: string;
  excerpt: string | null;
  code: boolean;
  /** Only a place this phone can open. */
  href?: string | null;
}

export function Place({ place }: { place: Placed }) {
  const where = (
    <>
      <Icon name={place.code ? 'file-code' : 'file-text'} size={14} />
      {place.text}
    </>
  );
  return (
    <>
      {place.href ? (
        <a className="meta pt-place" href={place.href}>
          {where}
        </a>
      ) : (
        <span className="meta pt-place">{where}</span>
      )}
      {place.excerpt ? <blockquote className={place.code ? 'writing-about pt-code' : 'writing-about'}>{place.excerpt}</blockquote> : null}
    </>
  );
}
