export type { Action, ActionName, Box, ClickModifier, Fingerprint, Plan, Point, Step, WaitCondition } from './plan/types.ts';
export { ACTION_NAMES, CLICK_MODIFIERS, WAIT_CONDITIONS } from './plan/types.ts';
export { validatePlan, parsePlan } from './plan/validate.ts';
export type { ProjectConfig } from './config.ts';
export { CONFIG_FILE, DEFAULTS, configPath, loadConfig, writeConfig } from './config.ts';
export { detectProject } from './detect.ts';
export type { BrowserConfig, BrowserSourceId, Viewport } from './engine/browser.ts';
export type { Clip, VoiceConfig, VoiceProvider, VoiceProviderId } from './voice/types.ts';
export { createVoice, DEFAULT_VOICE } from './voice/index.ts';
export { narrate } from './narration.ts';
export type { PlannerConfig, PlannerProviderId, PlannerRequest, Planner } from './planner/types.ts';
export { createPlanner, defaultPlannerConfig } from './planner/index.ts';
export type { NarrationRequest, PlanRequest } from './author.ts';
export { draftNarration, planDemo, plannerRepairer } from './author.ts';
export type { Change, FileChange } from './change.ts';
export { orderedCommits, readChange, readUncommitted, uncommittedFiles, UNCOMMITTED } from './change.ts';
export { snapshotPage } from './engine/snapshot.ts';
export type {
  Failure, Recording, RecordOptions, RecordProgress, RecordReport, Repairer, RepairDecision, RepairRecord, Take, TakeRunState, TakeSet,
  TakeStatus, TimelineEntry,
} from './takes.ts';
export { joinTakes, loadTakes, missingTakes, pruneTakes, recordTakes, takeShots, takeStatuses } from './takes.ts';
export { renderReport } from './report.ts';
export { writeOutputs } from './outputs.ts';
export type { LiveInput, LiveOption, LiveResult, LiveState, LiveTarget, PickVerb } from './live/types.ts';
export type { LiveOptions, LivePage } from './live/page.ts';
export { LiveBusy, openLivePage } from './live/page.ts';
export { actionsBefore } from './plan/before.ts';
export { appendTaught } from './plan/taught.ts';
export type { TargetApp } from './server.ts';
export { startTargetApp } from './server.ts';
export { displayPath, produce, RecordingFailed } from './produce.ts';
export type { ProduceOptions, ProduceResult } from './produce.ts';
export type { LoginWindow } from './auth.ts';
export { openLogin } from './auth.ts';
export type { Keys } from './user.ts';
export { authProfilePath, loadKeys, userDir } from './user.ts';
