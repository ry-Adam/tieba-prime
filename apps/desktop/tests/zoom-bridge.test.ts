import assert from 'node:assert/strict';
import Module from 'node:module';
import path from 'node:path';
import { describe, it } from 'node:test';
import type { TiebaDesktopAPI } from '../src/shared/types';

function loadPreloadApi(): { api: TiebaDesktopAPI; zoomCalls: number[]; restore: () => void } {
  const zoomCalls: number[] = [];
  let exposedApi: TiebaDesktopAPI | null = null;
  const internalModule = Module as unknown as {
    _load: (request: string, parent: NodeModule | null, isMain: boolean) => unknown;
  };
  const originalLoad = internalModule._load;
  const preloadPath = path.resolve(__dirname, '../../dist/preload/index.js');
  delete require.cache[preloadPath];

  internalModule._load = function patchedLoad(request, parent, isMain) {
    if (request === 'electron') {
      return {
        contextBridge: {
          exposeInMainWorld(key: string, api: TiebaDesktopAPI) {
            if (key === 'tiebaDesktop') exposedApi = api;
          },
        },
        ipcRenderer: {
          invoke: async () => null,
          on: () => undefined,
          removeListener: () => undefined,
        },
        webFrame: {
          setZoomFactor(factor: number) {
            zoomCalls.push(factor);
          },
        },
      };
    }
    return originalLoad.call(this, request, parent, isMain);
  };

  try {
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    require(preloadPath);
  } finally {
    internalModule._load = originalLoad;
  }

  assert.ok(exposedApi, 'preload must expose window.tiebaDesktop');
  return {
    api: exposedApi,
    zoomCalls,
    restore: () => {
      delete require.cache[preloadPath];
    },
  };
}

describe('preload zoom bridge', () => {
  it('exposes setZoomFactor and clamps values into [0.75, 1.5]', () => {
    const h = loadPreloadApi();
    try {
      assert.equal(h.api.setZoomFactor(1.2), 1.2);
      assert.equal(h.api.setZoomFactor(0.4), 0.75);
      assert.equal(h.api.setZoomFactor(2.4), 1.5);
      assert.equal(h.api.setZoomFactor(Number.NaN), 1);
      assert.equal(h.api.setZoomFactor(Number.POSITIVE_INFINITY), 1);
      assert.deepEqual(h.zoomCalls, [1.2, 0.75, 1.5, 1, 1]);
    } finally {
      h.restore();
    }
  });
});
