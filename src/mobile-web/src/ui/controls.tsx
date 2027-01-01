import type { ButtonHTMLAttributes, ReactNode } from 'react';
import { Icon, type IconName } from './icons';
import { appear } from '../state/appear';

export type Tone = 'primary' | 'secondary' | 'danger' | 'danger-outline';

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & { tone?: Tone };

export function Button({ tone = 'secondary', className = '', ...rest }: ButtonProps) {
  return <button type="button" className={`btn btn-${tone} ${className}`} {...rest} />;
}

export function ButtonLink({ tone = 'secondary', to, children }: { tone?: Tone; to: string; children: ReactNode }) {
  return (
    <a className={`btn btn-${tone}`} href={to}>
      {children}
    </a>
  );
}

export function IconButton({ icon, label, ...rest }: ButtonHTMLAttributes<HTMLButtonElement> & { icon: IconName; label: string }) {
  return (
    <button type="button" className="icon-btn" aria-label={label} title={label} {...rest}>
      <Icon name={icon} size={22} />
    </button>
  );
}

export function IconLink({ icon, label, to }: { icon: IconName; label: string; to: string }) {
  return (
    <a className="icon-btn" aria-label={label} title={label} href={to} data-back={icon === 'chevron-left' ? '' : undefined}>
      <Icon name={icon} size={22} />
    </a>
  );
}

export function Disc({ icon, tone, small }: { icon: IconName; tone: 'accent' | 'ok' | 'run' | 'muted' | 'danger'; small?: boolean }) {
  return (
    <span className={`disc disc-${tone}${small ? ' disc-small' : ''}`}>
      <Icon name={icon} size={small ? 13 : 17} />
    </span>
  );
}

export function Notice({ tone, icon, children, id }: { tone: 'ok' | 'danger' | 'muted'; icon: IconName; children: ReactNode; id?: string }) {
  return (
    <div ref={appear} id={id} className={`notice notice-${tone}`} role={tone === 'danger' ? 'alert' : 'status'}>
      <Icon name={icon} />
      <span>{children}</span>
    </div>
  );
}

export function Empty({ title, text, children }: { title: string; text?: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <p className="empty-title">{title}</p>
      {text ? <p>{text}</p> : null}
      {children}
    </div>
  );
}
