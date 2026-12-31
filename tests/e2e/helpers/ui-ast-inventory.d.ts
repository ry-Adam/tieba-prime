export interface PerViewAstStats {
  view: string;
  components: number;
  overlays: number;
  panes: number;
  tabGroups: number;
  tabValues: number;
  structuralIfs: number;
  overlayTriggers: number;
  controls: number;
  estSingleLayer: number;
  estCompositional: number;
}

export interface ScreenAstInventory {
  filesParsed: number;
  parseErrors: number;
  tier1Components: number;
  tier2BaseScreens: number;
  tier3CompositionalStates: number;
  tier4MobileVisualX8: number;
  tier4MobileVisualX16: number;
  globalOverlayStates: number;
  totalIfBlocks: number;
  totalStructuralIfs: number;
  totalStructuralBranches: number;
  totalTabModes: number;
  totalOverlayTriggers: number;
  totalStaticControls: number;
  perView: PerViewAstStats[];
}

export interface EventTypeAstStats {
  eventType: string;
  total: number;
  template: number;
  listener: number;
  files: number;
}

export interface EventFileAstStats {
  file: string;
  total: number;
  distinctEventTypes: number;
  topTypes: string;
}

export interface EventHandlerLocation {
  file: string;
  line: number;
  source: 'template' | 'listener';
  eventType: string;
  element: string;
}

export interface EventAstInventory {
  totalDomEventBindings: number;
  distinctDomEventTypes: number;
  customComponentCallbackProps: number;
  byEventType: EventTypeAstStats[];
  topFiles: EventFileAstStats[];
  handlers: EventHandlerLocation[];
}

export interface UiAstInventory {
  generatedAt: string;
  durationMs: number;
  screens: ScreenAstInventory;
  events: EventAstInventory;
}

export interface RuntimeEventError {
  eventType: string;
  target: string;
  message: string;
}

export interface RuntimeEventSnapshot {
  firedByType: Record<string, number>;
  listenerRegistrationsByType: Record<string, number>;
  uniqueTargetsByType: Record<string, number>;
  totalFiredEvents: number;
  errors: RuntimeEventError[];
}

export type EventCoverageStatus = 'COVERED' | 'REGISTERED_ONLY' | 'BLIND_SPOT';

export interface CoveredEventTypeRow {
  eventType: string;
  astBindings: number;
  runtimeFires: number;
  uniqueTargets: number;
  status: EventCoverageStatus;
}

export interface BlindSpotEventType {
  eventType: string;
  astBindings: number;
  status: EventCoverageStatus;
  locations: string[];
}

export interface RuntimeEventCoverageSummary {
  firedEventTypesCount: number;
  registeredEventTypesCount: number;
  distinctAstEventTypes: number;
  typeCoveragePct: number;
  coveredEventTypes: CoveredEventTypeRow[];
  blindSpotEventTypes: BlindSpotEventType[];
  handlerErrors: RuntimeEventError[];
}

export declare const RUNTIME_EVENT_TRACER_INIT_SCRIPT: string;

export declare function analyzeUiAstInventory(repoRoot?: string): UiAstInventory;

export declare function summarizeRuntimeEventCoverage(
  astEvents: EventAstInventory,
  runtimeSnapshot: RuntimeEventSnapshot | null | undefined,
): RuntimeEventCoverageSummary;

export declare function renderAstAndEventCoverageMarkdown(
  astInventory: UiAstInventory,
  runtimeEventSummary?: RuntimeEventCoverageSummary | null,
  liveStatesCount?: number,
): string;
