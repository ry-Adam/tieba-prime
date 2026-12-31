import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  ViewportCoordinator,
  computeEffectiveRect,
  type ManagedViewportView,
  type ModalSnapshotEvent,
  type ViewHostAdapter,
  type WindowSize,
} from '../src/main/viewport-coordinator';
import { parseTiebaLink } from '../src/shared/tieba-url';
import type { ContentRect } from '../src/shared/types';

interface FakeView extends ManagedViewportView {
  bounds: ContentRect | null;
  visible: boolean;
  destroyed: boolean;
  destroyCount: number;
  captureCount: number;
}

function createFakeHost(initialSize: WindowSize = { width: 1280, height: 800 }) {
  let size = { ...initialSize };
  const attached: string[] = [];
  const operations: string[] = [];

  const host: ViewHostAdapter = {
    attach(view) {
      if (!attached.includes(view.id)) {
        attached.push(view.id);
      }
      operations.push(`attach:${view.id}`);
    },
    detach(view) {
      const idx = attached.indexOf(view.id);
      if (idx !== -1) attached.splice(idx, 1);
      operations.push(`detach:${view.id}`);
    },
    getWindowSize() {
      return { ...size };
    },
  };

  return {
    host,
    attached,
    operations,
    setWindowSize(next: WindowSize) {
      size = { ...next };
    },
  };
}

function createFakeView(
  id: string,
  captureImpl: () => Promise<string | null> = async () =>
    `data:image/png;base64,snapshot-${id}`,
): FakeView {
  const view: FakeView = {
    id,
    bounds: null,
    visible: false,
    destroyed: false,
    destroyCount: 0,
    captureCount: 0,
    setBounds(rect) {
      view.bounds = { ...rect };
    },
    setVisible(visible) {
      view.visible = visible;
    },
    async captureSnapshot() {
      view.captureCount += 1;
      return captureImpl();
    },
    destroy() {
      view.destroyed = true;
      view.destroyCount += 1;
    },
  };
  return view;
}

describe('computeEffectiveRect', () => {
  it('subtracts rightDrawerWidth and clamps to window bounds', () => {
    const rect = computeEffectiveRect(
      { x: 220, y: 48, width: 1060, height: 752 },
      360,
      { width: 1280, height: 800 },
    );
    assert.deepEqual(rect, { x: 220, y: 48, width: 700, height: 752 });
  });

  it('never returns negative width or height when drawer exceeds content width', () => {
    const rect = computeEffectiveRect(
      { x: 200, y: 40, width: 300, height: 500 },
      600,
      { width: 500, height: 400 },
    );
    assert.deepEqual(rect, { x: 200, y: 40, width: 0, height: 360 });
  });
});

describe('ViewportCoordinator state machine', () => {
  it('shrinks native view smoothly when right drawer opens and expands when closed', () => {
    const env = createFakeHost({ width: 1400, height: 900 });
    const coordinator = new ViewportCoordinator({ host: env.host });
    const view = createFakeView('tab-1');

    coordinator.registerView(view);
    coordinator.updateLayout({
      activeWebTabId: 'tab-1',
      contentRect: { x: 240, y: 44, width: 1160, height: 856 },
      rightDrawerWidth: 0,
    });

    assert.deepEqual(env.attached, ['tab-1']);
    assert.equal(view.visible, true);
    assert.deepEqual(view.bounds, { x: 240, y: 44, width: 1160, height: 856 });

    // Open user profile / assistant drawer (380px wide)
    const narrowed = coordinator.updateLayout({ rightDrawerWidth: 380 });
    assert.deepEqual(narrowed.effectiveRect, { x: 240, y: 44, width: 780, height: 856 });
    assert.deepEqual(view.bounds, { x: 240, y: 44, width: 780, height: 856 });
    assert.equal(narrowed.isViewVisible, true);

    // Resize window smaller and verify sync
    env.setWindowSize({ width: 1000, height: 700 });
    const resized = coordinator.handleWindowResize();
    assert.deepEqual(resized.effectiveRect, { x: 240, y: 44, width: 380, height: 656 });
    assert.deepEqual(view.bounds, { x: 240, y: 44, width: 380, height: 656 });

    // Close drawer
    const restored = coordinator.updateLayout({ rightDrawerWidth: 0 });
    assert.deepEqual(restored.effectiveRect, { x: 240, y: 44, width: 760, height: 656 });
    assert.deepEqual(view.bounds, { x: 240, y: 44, width: 760, height: 656 });
  });

  it('hides native view on zero effective width even with no modal open', () => {
    const env = createFakeHost({ width: 600, height: 500 });
    const coordinator = new ViewportCoordinator({ host: env.host });
    const view = createFakeView('tab-1');

    coordinator.registerView(view);
    coordinator.updateLayout({
      activeWebTabId: 'tab-1',
      contentRect: { x: 200, y: 40, width: 400, height: 460 },
      rightDrawerWidth: 420,
    });

    assert.equal(view.visible, false);
    assert.deepEqual(env.attached, []);
    assert.equal(coordinator.getState().isViewVisible, false);
  });

  it('captures snapshot before detaching on modal open and restores when modalCount returns to 0', async () => {
    const env = createFakeHost({ width: 1280, height: 800 });
    const snapshots: ModalSnapshotEvent[] = [];
    const coordinator = new ViewportCoordinator({
      host: env.host,
      onSnapshotChange: (event) => snapshots.push(event),
    });

    const view = createFakeView('tab-1', async () => {
      env.operations.push('capture:tab-1');
      return 'data:image/png;base64,fake-png';
    });

    coordinator.registerView(view);
    coordinator.updateLayout({
      activeWebTabId: 'tab-1',
      contentRect: { x: 200, y: 40, width: 1080, height: 760 },
      rightDrawerWidth: 0,
    });
    env.operations.length = 0;

    // First modal opens (0 -> 1): snapshot MUST occur before detach
    const s1 = await coordinator.setModalOverlayActive(true);
    assert.equal(s1.modalCount, 1);
    assert.equal(s1.isViewVisible, false);
    assert.equal(s1.snapshotDataUrl, 'data:image/png;base64,fake-png');
    assert.equal(view.visible, false);
    assert.deepEqual(env.attached, []);
    assert.deepEqual(env.operations, ['capture:tab-1', 'detach:tab-1']);
    assert.equal(snapshots.length, 1);
    assert.equal(snapshots[0].dataUrl, 'data:image/png;base64,fake-png');

    // Second stacked modal opens (1 -> 2): no duplicate capture
    const s2 = await coordinator.setModalOverlayActive(true);
    assert.equal(s2.modalCount, 2);
    assert.equal(view.captureCount, 1);
    assert.deepEqual(env.attached, []);

    // First modal closes (2 -> 1): still hidden
    const s3 = await coordinator.setModalOverlayActive(false);
    assert.equal(s3.modalCount, 1);
    assert.equal(s3.isViewVisible, false);
    assert.deepEqual(env.attached, []);

    // Final modal closes (1 -> 0): snapshot cleared and view re-attached immediately
    const s4 = await coordinator.setModalOverlayActive(false);
    assert.equal(s4.modalCount, 0);
    assert.equal(s4.snapshotDataUrl, null);
    assert.equal(s4.isViewVisible, true);
    assert.equal(view.visible, true);
    assert.deepEqual(env.attached, ['tab-1']);
    assert.equal(snapshots.at(-1)?.dataUrl, null);
    assert.equal(snapshots.at(-1)?.modalCount, 0);

    // Extra close never drops below 0
    const s5 = await coordinator.setModalOverlayActive(false);
    assert.equal(s5.modalCount, 0);
  });

  it('tracks named modal sources idempotently', async () => {
    const env = createFakeHost();
    const coordinator = new ViewportCoordinator({ host: env.host });
    const view = createFakeView('tab-1');
    coordinator.registerView(view);
    coordinator.updateLayout({
      activeWebTabId: 'tab-1',
      contentRect: { x: 0, y: 0, width: 1280, height: 800 },
    });

    await coordinator.setModalOverlayActive(true, 'cmdk');
    await coordinator.setModalOverlayActive(true, 'cmdk'); // duplicate open ignored
    assert.equal(coordinator.getState().modalCount, 1);

    await coordinator.setModalOverlayActive(true, 'confirm-card');
    assert.equal(coordinator.getState().modalCount, 2);

    await coordinator.setModalOverlayActive(false, 'unknown-source'); // ignored
    assert.equal(coordinator.getState().modalCount, 2);

    await coordinator.setModalOverlayActive(false, 'cmdk');
    assert.equal(coordinator.getState().modalCount, 1);
    assert.equal(coordinator.getState().isViewVisible, false);

    await coordinator.setModalOverlayActive(false, 'confirm-card');
    assert.equal(coordinator.getState().modalCount, 0);
    assert.equal(coordinator.getState().isViewVisible, true);
  });

  it('aborts stale hide transition if modal closes before slow snapshot resolves', async () => {
    const env = createFakeHost();
    const coordinator = new ViewportCoordinator({
      host: env.host,
      snapshotTimeoutMs: 200,
    });

    let resolveSnapshot!: (value: string | null) => void;
    const view = createFakeView(
      'tab-1',
      () => new Promise<string | null>((resolve) => { resolveSnapshot = resolve; }),
    );
    coordinator.registerView(view);
    coordinator.updateLayout({
      activeWebTabId: 'tab-1',
      contentRect: { x: 0, y: 0, width: 1280, height: 800 },
    });

    const opening = coordinator.setModalOverlayActive(true);
    const closed = await coordinator.setModalOverlayActive(false);
    resolveSnapshot('data:image/png;base64,late');
    await opening;

    assert.equal(closed.modalCount, 0);
    assert.equal(coordinator.getState().isViewVisible, true);
    assert.equal(coordinator.getState().snapshotDataUrl, null);
    assert.deepEqual(env.attached, ['tab-1']);
  });

  it('still hides native view when a second nested modal opens while first snapshot is pending', async () => {
    const env = createFakeHost();
    const coordinator = new ViewportCoordinator({
      host: env.host,
      snapshotTimeoutMs: 500,
    });

    let resolveSnapshot!: (value: string | null) => void;
    const view = createFakeView(
      'tab-1',
      () => new Promise<string | null>((resolve) => { resolveSnapshot = resolve; }),
    );
    coordinator.registerView(view);
    coordinator.updateLayout({
      activeWebTabId: 'tab-1',
      contentRect: { x: 0, y: 0, width: 1280, height: 800 },
    });

    const firstOpen = coordinator.setModalOverlayActive(true, 'modal-a');
    // Second modal opens before the first capture resolves.
    const secondState = await coordinator.setModalOverlayActive(true, 'modal-b');
    assert.equal(secondState.modalCount, 2);
    assert.equal(secondState.isViewVisible, false);
    assert.deepEqual(env.attached, []);

    resolveSnapshot('data:image/png;base64,stale');
    await firstOpen;

    // Native view must stay hidden and stale snapshot must not overwrite current state.
    assert.equal(coordinator.getState().modalCount, 2);
    assert.equal(coordinator.getState().isViewVisible, false);
    assert.equal(coordinator.getState().snapshotDataUrl, null);
    assert.deepEqual(env.attached, []);

    await coordinator.setModalOverlayActive(false, 'modal-a');
    assert.equal(coordinator.getState().modalCount, 1);
    assert.equal(coordinator.getState().isViewVisible, false);

    await coordinator.setModalOverlayActive(false, 'modal-b');
    assert.equal(coordinator.getState().modalCount, 0);
    assert.equal(coordinator.getState().isViewVisible, true);
    assert.deepEqual(env.attached, ['tab-1']);
  });

  it('still hides native view even if captureSnapshot fails or times out', async () => {
    const env = createFakeHost();
    const coordinator = new ViewportCoordinator({
      host: env.host,
      snapshotTimeoutMs: 30,
    });
    const view = createFakeView(
      'tab-1',
      () => new Promise<string | null>(() => { /* intentionally never resolves */ }),
    );
    coordinator.registerView(view);
    coordinator.updateLayout({
      activeWebTabId: 'tab-1',
      contentRect: { x: 0, y: 0, width: 1280, height: 800 },
    });

    const state = await coordinator.setModalOverlayActive(true);
    assert.equal(state.modalCount, 1);
    assert.equal(state.snapshotDataUrl, null);
    assert.equal(state.isViewVisible, false);
    assert.deepEqual(env.attached, []);
  });

  it('switches tabs cleanly and destroys removed tabs exactly once', () => {
    const env = createFakeHost();
    const activeChanges: Array<string | null> = [];
    const coordinator = new ViewportCoordinator({
      host: env.host,
      onActiveTabChange: (id) => activeChanges.push(id),
    });

    const v1 = createFakeView('tab-1');
    const v2 = createFakeView('tab-2');
    coordinator.registerView(v1);
    coordinator.registerView(v2);
    coordinator.updateLayout({
      activeWebTabId: 'tab-1',
      contentRect: { x: 100, y: 50, width: 1180, height: 750 },
    });

    assert.deepEqual(env.attached, ['tab-1']);
    assert.equal(v1.visible, true);
    assert.equal(v2.visible, false);

    coordinator.setActiveTab('tab-2');
    assert.deepEqual(env.attached, ['tab-2']);
    assert.equal(v1.visible, false);
    assert.equal(v2.visible, true);

    assert.equal(coordinator.unregisterView('tab-2'), true);
    assert.equal(coordinator.unregisterView('tab-2'), false);
    assert.equal(v2.destroyCount, 1);
    assert.deepEqual(env.attached, []);
    assert.equal(coordinator.getState().activeWebTabId, null);

    coordinator.disposeAll();
    assert.equal(v1.destroyCount, 1);
    assert.deepEqual(coordinator.listViewIds(), []);
    assert.deepEqual(activeChanges, ['tab-1', 'tab-2', null]);
  });

  it('supports Round 4 0px hidden sidebar and shrinks by rightDrawerWidth', () => {
    const env = createFakeHost({ width: 1440, height: 900 });
    const coordinator = new ViewportCoordinator({ host: env.host });
    const view = createFakeView('tab-r4');

    coordinator.registerView(view);
    const full = coordinator.updateLayout({
      activeWebTabId: 'tab-r4',
      contentRect: { x: 0, y: 56, width: 1440, height: 844 },
      rightDrawerWidth: 0,
    });
    assert.equal(full.effectiveRect.x, 0);
    assert.equal(full.effectiveRect.width, 1440);
    assert.equal(full.isViewVisible, true);
    assert.deepEqual(view.bounds, { x: 0, y: 56, width: 1440, height: 844 });

    const shrunk = coordinator.updateLayout({ rightDrawerWidth: 360 });
    assert.equal(shrunk.effectiveRect.x, 0);
    assert.equal(shrunk.effectiveRect.width, 1080);
    assert.deepEqual(view.bounds, { x: 0, y: 56, width: 1080, height: 844 });
  });

  it('tracks sidebar-drawer overlay idempotently and stacks cleanly with palette', async () => {
    const env = createFakeHost({ width: 1440, height: 900 });
    const coordinator = new ViewportCoordinator({ host: env.host });
    const view = createFakeView('tab-drawer');

    coordinator.registerView(view);
    coordinator.updateLayout({
      activeWebTabId: 'tab-drawer',
      contentRect: { x: 0, y: 56, width: 1440, height: 844 },
      rightDrawerWidth: 0,
    });

    // Duplicate open on sidebar-drawer must stay at 1; single close immediately restores 0.
    const d1 = await coordinator.setModalOverlayActive(true, 'sidebar-drawer');
    const d2 = await coordinator.setModalOverlayActive(true, 'sidebar-drawer');
    assert.equal(d1.modalCount, 1);
    assert.equal(d2.modalCount, 1);
    assert.equal(d2.isViewVisible, false);

    const closed = await coordinator.setModalOverlayActive(false, 'sidebar-drawer');
    assert.equal(closed.modalCount, 0);
    assert.equal(closed.isViewVisible, true);

    // Multi-layer stacking: sidebar-drawer + palette -> 0 -> 1 -> 2 -> 1 -> 0.
    const s1 = await coordinator.setModalOverlayActive(true, 'sidebar-drawer');
    assert.equal(s1.modalCount, 1);
    assert.equal(s1.isViewVisible, false);

    const s2 = await coordinator.setModalOverlayActive(true, 'palette');
    assert.equal(s2.modalCount, 2);
    assert.equal(s2.isViewVisible, false);

    const s3 = await coordinator.setModalOverlayActive(false, 'sidebar-drawer');
    assert.equal(s3.modalCount, 1);
    assert.equal(s3.isViewVisible, false);

    const s4 = await coordinator.setModalOverlayActive(false, 'palette');
    assert.equal(s4.modalCount, 0);
    assert.equal(s4.isViewVisible, true);
  });
});

describe('parseTiebaLink', () => {
  it('parses thread, user, and forum links accurately', () => {
    assert.deepEqual(parseTiebaLink('https://tieba.baidu.com/p/987654321?pid=123456'), {
      kind: 'thread',
      url: 'https://tieba.baidu.com/p/987654321?pid=123456',
      tid: 987654321,
      pid: 123456,
    });
    assert.deepEqual(
      parseTiebaLink('https://tieba.baidu.com/home/main?id=tb.1.abc&un=tester'),
      {
        kind: 'user',
        url: 'https://tieba.baidu.com/home/main?id=tb.1.abc&un=tester',
        portrait: 'tb.1.abc',
        userName: 'tester',
      },
    );
    assert.deepEqual(parseTiebaLink('https://tieba.baidu.com/f?kw=rust'), {
      kind: 'forum',
      url: 'https://tieba.baidu.com/f?kw=rust',
      fname: 'rust',
      fid: undefined,
    });
    assert.equal(parseTiebaLink('https://example.com/p/123').kind, 'other');
  });
});
