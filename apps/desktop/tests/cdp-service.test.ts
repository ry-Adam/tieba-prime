import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import type { WebContents } from 'electron';
import { CdpService, isLoginHostUrl } from '../src/main/cdp-service';

function makeFakeWebContents(options: {
  url: string;
  title?: string;
  attachError?: Error;
  domRoot?: Record<string, unknown>;
  captureThrows?: boolean;
}): WebContents {
  let attached = false;
  return {
    isDestroyed: () => false,
    getURL: () => options.url,
    getTitle: () => options.title ?? 'Test Page',
    capturePage: async () => {
      if (options.captureThrows) throw new Error('capturePage failed');
      return {
        toPNG: () => Buffer.from([1, 2, 3]),
        getSize: () => ({ width: 100, height: 100 }),
      };
    },
    debugger: {
      isAttached: () => attached,
      attach: () => {
        if (options.attachError) throw options.attachError;
        attached = true;
      },
      detach: () => {
        attached = false;
      },
      sendCommand: async (method: string) => {
        if (method === 'DOM.getDocument') {
          return {
            root: options.domRoot ?? {
              nodeType: 1,
              nodeName: 'BODY',
              children: [{ nodeType: 3, nodeName: '#text', nodeValue: 'Hello Tieba' }],
            },
          };
        }
        throw new Error(`Unexpected command: ${method}`);
      },
    },
  } as unknown as WebContents;
}

describe('CdpService security and attach failure handling', () => {
  it('identifies Baidu login hosts accurately', () => {
    assert.equal(isLoginHostUrl('https://passport.baidu.com/v2/?login'), true);
    assert.equal(isLoginHostUrl('https://wappass.baidu.com/passport/'), true);
    assert.equal(isLoginHostUrl('https://sub.passport.baidu.com/login'), true);
    assert.equal(isLoginHostUrl('https://tieba.baidu.com/f?kw=test'), false);
    assert.equal(isLoginHostUrl('not-a-url'), false);
  });

  it('excludes tabs marked as isLoginTab from screenshot and read-only summary', async () => {
    const wc = makeFakeWebContents({ url: 'https://tieba.baidu.com/' });
    const service = new CdpService({
      getWebContents: () => wc,
      isLoginTab: (tabId) => tabId === 'login-1',
    });

    await assert.rejects(
      () => service.captureFullPageScreenshot('login-1'),
      /登录标签页/,
    );
    await assert.rejects(
      () => service.getReadOnlyPageSummary('login-1'),
      /登录标签页/,
    );
  });

  it('excludes login-host tabs even when isLoginTab callback is absent', async () => {
    const wc = makeFakeWebContents({ url: 'https://passport.baidu.com/v2/?login' });
    const service = new CdpService({
      getWebContents: () => wc,
    });

    await assert.rejects(
      () => service.captureFullPageScreenshot('tab-passport'),
      /登录标签页/,
    );
    await assert.rejects(
      () => service.getReadOnlyPageSummary('tab-passport'),
      /登录标签页/,
    );
  });

  it('degrades gracefully when debugger.attach throws in getReadOnlyPageSummary', async () => {
    const wc = makeFakeWebContents({
      url: 'https://tieba.baidu.com/p/12345',
      title: '测试帖子',
      attachError: new Error('Another debugger is already attached'),
    });
    const service = new CdpService({
      getWebContents: () => wc,
      isLoginTab: () => false,
    });

    const summary = await service.getReadOnlyPageSummary('tab-normal');
    assert.deepEqual(summary, {
      url: 'https://tieba.baidu.com/p/12345',
      title: '测试帖子',
      textExcerpt: '',
      truncated: false,
    });
  });

  it('returns extracted plain text when debugger attaches cleanly', async () => {
    const wc = makeFakeWebContents({
      url: 'https://tieba.baidu.com/p/67890',
      title: '正常帖子',
    });
    const service = new CdpService({
      getWebContents: () => wc,
      isLoginTab: () => false,
    });

    const summary = await service.getReadOnlyPageSummary('tab-ok', 100);
    assert.equal(summary.url, 'https://tieba.baidu.com/p/67890');
    assert.equal(summary.title, '正常帖子');
    assert.equal(summary.textExcerpt, 'Hello Tieba');
    assert.equal(summary.truncated, false);
  });
});
