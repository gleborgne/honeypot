// The open pull requests of a project, and what the agents repair on them without being told to.

import { api } from '../api/client';
import type { ProjectChange } from '../api/types/ProjectChange';
import type { PullsPage } from '../api/types/PullsPage';
import type { PullView } from '../api/types/PullView';
import { useWords } from '../i18n/strings';
import { useResource } from '../state/resource';
import { href } from '../state/router';
import { Button, ButtonLink, IconButton, Notice } from '../ui/controls';
import { GroupTitle } from '../ui/glance';
import { Icon } from '../ui/icons';
import { Loaded } from '../ui/layout';
import { useProjectChange } from './project-change';

export function Pulls({ id }: { id: string }) {
  const { t } = useWords();
  const pulls = useResource(`pulls:${id}`, () => api.projectPulls(id));
  const { change, disabled, sheet } = useProjectChange(id);
  const repair = (pull: PullView) =>
    void change(
      { what: 'repair', url: pull.url },
      {
        first: { title: t('projects.repair_title'), text: t('projects.repair_text'), command: pull.title, safe: t('common.cancel'), button: t('projects.repair_yes') },
        said: { text: t('projects.repairing') },
      },
    );
  return (
    <Loaded resource={pulls}>
      {(page) => (
        <div className="gl-list">
          <GroupTitle title={page.title}>
            {page.read ? <span className="gl-when">{page.read}</span> : null}
            <IconButton icon="rotate-ccw" label={t('projects.refresh')} disabled={disabled} onClick={() => void change({ what: 'refresh_pulls' })} />
          </GroupTitle>
          {page.error ? (
            <Notice tone="danger" icon="triangle-alert">
              {page.error}
            </Notice>
          ) : null}
          {page.pulls.length === 0 ? <p className="subtle">{t('projects.pulls_none')}</p> : null}
          {page.pulls.map((pull) => (
            <Pull key={pull.url} pull={pull} disabled={disabled} repair={() => repair(pull)} />
          ))}
          <Rules page={page} disabled={disabled} change={(what, on) =>
            void change(what, on ? { first: { title: t('projects.rule_title'), text: t('projects.rule_text'), safe: t('common.cancel'), button: t('projects.rule_yes') } } : {})
          } />
          {sheet}
        </div>
      )}
    </Loaded>
  );
}

function Pull({ pull, disabled, repair }: { pull: PullView; disabled: boolean; repair: () => void }) {
  const { t } = useWords();
  return (
    <section className={`card gl-card${pull.yours ? ' waiting' : ''}`}>
      <h3 className="gl-title lb-whole">{pull.title}</h3>
      <code className="pj-route">{pull.route}</code>
      <span className="chips pj-signs">
        {pull.signs.map((sign) => (
          <span key={sign.text} className={`pj-sign pj-${sign.tone}`}>
            {sign.text}
          </span>
        ))}
      </span>
      {pull.trouble ? <p>{pull.trouble}</p> : null}
      {pull.failed ? <p className="gl-small">{pull.failed}</p> : null}
      {pull.remarks.map((remark, index) => (
        <blockquote key={index} className="pj-remark">
          <strong>{remark.author}</strong>
          {remark.place ? <code>{remark.place}</code> : null}
          <p>{remark.text}</p>
          {remark.stranger ? (
            <p className="gl-alert pj-stranger">
              <Icon name="triangle-alert" size={16} />
              <span>{remark.stranger}</span>
            </p>
          ) : null}
        </blockquote>
      ))}
      {pull.more ? <p className="gl-small">{pull.more}</p> : null}
      <div className="buttons">
        {pull.can_repair ? (
          <Button tone="primary" disabled={disabled} onClick={repair}>
            {t('projects.repair')}
          </Button>
        ) : null}
        <ButtonLink to={href('tasks', pull.task)}>{t('projects.see_task')}</ButtonLink>
        {pull.link ? (
          <a className="btn btn-secondary" href={pull.link} target="_blank" rel="noopener noreferrer">
            <Icon name="external-link" size={16} />
            {pull.open}
          </a>
        ) : null}
      </div>
    </section>
  );
}

function Rules({ page, disabled, change }: { page: PullsPage; disabled: boolean; change: (what: ProjectChange, on: boolean) => void }) {
  const { t } = useWords();
  const { fix_tests, fix_remarks } = page;
  return (
    <>
      <fieldset className="options">
        <legend>{t('projects.rules')}</legend>
        <label>
          <input
            type="checkbox"
            checked={fix_tests}
            disabled={disabled}
            onChange={() => change({ what: 'set_rules', fix_tests: !fix_tests, fix_remarks }, !fix_tests)}
          />
          <span className="stack">
            {t('projects.rule_tests')}
            <small className="subtle">{t('projects.rule_tests_help')}</small>
          </span>
        </label>
        <label>
          <input
            type="checkbox"
            checked={fix_remarks}
            disabled={disabled}
            onChange={() => change({ what: 'set_rules', fix_tests, fix_remarks: !fix_remarks }, !fix_remarks)}
          />
          <span className="stack">
            {t('projects.rule_remarks')}
            <small className="subtle">{t('projects.rule_remarks_help')}</small>
          </span>
        </label>
      </fieldset>
      <p className="gl-small">{t('projects.rule_merge')}</p>
    </>
  );
}
