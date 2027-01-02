import { spawnSync } from 'node:child_process';
import { describe, expect, it } from 'vitest';

describe('signed release context gate', () => {
  const validate = (signed: string, event: string, ref: string) => spawnSync(
    process.execPath, ['scripts/release-update.mjs', 'validate-context'],
    { encoding: 'utf8', env: { ...process.env, SIGNED_UPDATER: signed, EVENT_NAME: event, REF: ref } },
  );

  it('accepts only an explicit main dispatch when signed output is requested', () => {
    expect(validate('true', 'workflow_dispatch', 'refs/heads/main').status).toBe(0);
    for (const [event, ref] of [
      ['workflow_dispatch', 'refs/tags/v2.2.0'],
      ['workflow_dispatch', 'refs/heads/other'],
      ['push', 'refs/heads/main'],
      ['push', 'refs/tags/v2.2.0'],
    ]) {
      const result = validate('true', event, ref);
      expect(result.status).not.toBe(0);
      expect(result.stderr).toContain('explicit main-branch workflow dispatch');
    }
  });

  it('leaves existing unsigned release paths unchanged and rejects an invalid mode', () => {
    expect(validate('false', 'push', 'refs/tags/v2.2.0').status).toBe(0);
    expect(validate('false', 'workflow_dispatch', 'refs/heads/main').status).toBe(0);
    expect(validate('false', 'workflow_dispatch', 'refs/tags/v2.2.0').status).toBe(0);
    expect(validate('', 'workflow_dispatch', 'refs/heads/main').status).not.toBe(0);
  });
});
