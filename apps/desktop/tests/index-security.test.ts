import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { Session } from 'electron';
import {
  handleMainCertificateError,
  hardenDefaultSession,
  shouldResetAllowedAppOrigin,
} from '../src/main/window-config';

describe('Main window defense-in-depth helpers', () => {
  it('hardenDefaultSession installs deny-all permission request and check handlers', () => {
    let requestHandler:
      | ((wc: unknown, permission: string, callback: (allowed: boolean) => void) => void)
      | undefined;
    let checkHandler: (() => boolean) | undefined;

    const fakeSession = {
      setPermissionRequestHandler: (fn: typeof requestHandler) => {
        requestHandler = fn;
      },
      setPermissionCheckHandler: (fn: typeof checkHandler) => {
        checkHandler = fn;
      },
    } as unknown as Session;

    hardenDefaultSession(fakeSession);

    const reqFn = requestHandler as
      | ((wc: unknown, permission: string, callback: (allowed: boolean) => void) => void)
      | undefined;
    const chkFn = checkHandler as (() => boolean) | undefined;
    assert.equal(typeof reqFn, 'function');
    assert.equal(typeof chkFn, 'function');

    let granted: boolean | null = null;
    reqFn!({}, 'camera', (allowed) => {
      granted = allowed;
    });
    assert.equal(granted, false);
    assert.equal(chkFn!(), false);
  });

  it('handleMainCertificateError rejects untrusted certs in non-dev mode', () => {
    let prevented = false;
    let trusted: boolean | null = null;
    handleMainCertificateError(
      {
        preventDefault: () => {
          prevented = true;
        },
      },
      (isTrusted) => {
        trusted = isTrusted;
      },
      false,
    );
    assert.equal(prevented, true);
    assert.equal(trusted, false);

    let devPrevented = false;
    let devTrusted: boolean | null = null;
    handleMainCertificateError(
      {
        preventDefault: () => {
          devPrevented = true;
        },
      },
      (isTrusted) => {
        devTrusted = isTrusted;
      },
      true,
    );
    assert.equal(devPrevented, false);
    assert.equal(devTrusted, null);
  });

  it('shouldResetAllowedAppOrigin resets on core stop, error, or restart only', () => {
    assert.equal(shouldResetAllowedAppOrigin('stopped'), true);
    assert.equal(shouldResetAllowedAppOrigin('error'), true);
    assert.equal(shouldResetAllowedAppOrigin('restarting'), true);
    assert.equal(shouldResetAllowedAppOrigin('starting'), false);
    assert.equal(shouldResetAllowedAppOrigin('ready'), false);
  });
});
