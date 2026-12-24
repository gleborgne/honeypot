import type { ButtonHTMLAttributes, ReactNode } from 'react';
import { Icon, type IconName } from './icons';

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
    <a className="icon-btn" aria-label={label} title={label} href={to}>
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

export function Progress({ done, label }: { done: number; label: string }) {
  const percent = Math.round(Math.min(1, Math.max(0, done)) * 100);
  return (
    <span className="bar" role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
      <span style={{ width: `${percent}%` }} />
    </span>
  );
}

export function Notice({ tone, icon, children, id }: { tone: 'ok' | 'danger' | 'muted'; icon: IconName; children: ReactNode; id?: string }) {
  return (
    <div id={id} className={`notice notice-${tone}`} role={tone === 'danger' ? 'alert' : 'status'}>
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
