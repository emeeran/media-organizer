// App shell composition: flat sidebar + table region +
// status bar + action bar + path panels (UX concept replicated from
// all code original.

import { useEffect, useMemo, useState } from "react";
import {
  exportReport,
  REPORT_FORMATS,
  type ReportFormat,
} from "./report";
import ToolSidebar, { type ToolKey } from "./components/layout/ToolSidebar";
import AppShell from "./components/layout/AppShell";
import StatusBar from "./components/layout/StatusBar";
import ActionBar from "./components/layout/ActionBar";
import PathPanels from "./components/layout/PathPanels";
import SearchSettings from "./components/layout/SearchSettings";
import DetectForm from "./components/DetectForm";
import OrganizeForm from "./components/OrganizeForm";
import Convert from "./components/Convert";
import Tools from "./components/Tools";
import { ToolTable, useToolViewData } from "./components/tool/ToolView";
import { DuplicatesTable, OrganizeTable } from "./components/tool/RunView";
import ExifView from "./components/tool/ExifView";
import ConverterView from "./components/tool/ConverterView";
import CleanToolsView from "./components/tool/CleanToolsView";
import RenamerView from "./components/tool/RenamerView";
import HistoryView from "./components/HistoryView";
import Settings from "./components/Settings";
import Dedication from "./components/Dedication";
import { SessionProvider } from "./state/SessionContext";
import { useTheme } from "./hooks/useTheme";
import { useRunPipeline, SORTS } from "./hooks/useRunPipeline";
import {
  useToolSessionController,
  type PathConfig,
} from "./hooks/useToolSessionController";
import type { ToolId } from "./api";

type View = ToolKey;

function AppInner() {
  const [view, setView] = useState<View>("duplicates");
  const { theme, setTheme } = useTheme();
  const run = useRunPipeline();
  const ctrl = useToolSessionController();
  // "pipeline" = detected duplicates move; "tool" = standalone-tool quarantine.
  // Both relocate files, so both confirm — the 12 scan tools used to move on a
  // single click while every other destructive view confirmed first.
  const [confirmMove, setConfirmMove] = useState<"pipeline" | "tool" | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);

  const {
    phase, busy, preview, error: runError, progress, config, patch,
    handleRun, doMove, handleCancel, resumable, resume, discardCp,
    startedAt, runId,
  } = run;

  // Feed the active pipeline run id to the controller so engine hashing
  // events (tool://progress with op_id = run_id) reach the status bar live.
  useEffect(() => {
    ctrl.trackRun(busy ? runId : null);
  }, [runId, busy, ctrl.trackRun]);

  const { session } = ctrl;
  const isStandaloneTool = !["duplicates", "organize", "settings", "history", "exif-remover", "converter", "clean-tools", "renamer", "dedication"].includes(view);
  const toolId = view as ToolId;
  const toolView = useToolViewData(toolId, ctrl);

  const statusBar = useMemo(() => {
    const running = busy || session.running || ctrl.runningOpId !== null;
    // Live engine/util progress wins while anything is in flight — this now
    // covers tool scans, the pipeline's hashing/detecting phase (bridged with
    // op_id = run_id), converts, sanitize, and exif strips.
    const liveOp = running ? ctrl.opProgress ?? null : null;
    return (
      <StatusBar
        text={
          running
            ? null
            : toolView.statusText ??
              (view === "duplicates"
                ? preview
                  ? `${preview.summary.duplicate_groups} duplicate group${preview.summary.duplicate_groups === 1 ? "" : "s"} · ${preview.summary.dupes_to_quarantine} to quarantine`
                  : null
                : null)
        }
        error={ctrl.error ?? runError}
        op={liveOp}
        progress={running && !liveOp ? progress : null}
        startedAt={startedAt.current}
        onStop={() => void ctrl.cancelRunningOp(() => handleCancel())}
        paused={ctrl.paused}
        onTogglePause={() => void ctrl.togglePause(() => handleCancel())}
        theme={theme}
        onTheme={setTheme}
      />
    );
  }, [busy, session.running, ctrl.runningOpId, toolView.statusText, view, preview,
      ctrl.error, runError, ctrl.opProgress, progress, startedAt, ctrl.cancelRunningOp, handleCancel,
      theme, setTheme, ctrl.paused, ctrl.togglePause]);

  const actionBar = useMemo(() => {
    const hasResults = toolView.hasResults || !!preview;
    return (
      <ActionBar
        scanning={session.running}
        onScan={() => {
          if (isStandaloneTool) void ctrl.startScan(toolId);
          else void handleRun();
        }}
        onSelectRule={(rule) => void ctrl.applyRule(rule)}
        onMove={() => setConfirmMove(isStandaloneTool ? "tool" : "pipeline")}
        moveLabel={isStandaloneTool ? "Move" : "Move duplicates"}
        moveDisabled={busy || (isStandaloneTool ? false : phase !== "previewed")}
        onSave={(fmt) => {
          if (isStandaloneTool) ctrl.exportCsv(toolId);
          else if (preview) exportReport(preview, fmt as ReportFormat);
        }}
        saveFormats={
          isStandaloneTool
            ? [{ key: "csv", label: "CSV (results)" }]
            : REPORT_FORMATS.map((f) => ({ key: f.key, label: `${f.label} report`, hint: `.${f.ext}` }))
        }
        onSort={(k) => run.setSort(k as never)}
        sorts={SORTS.map((s) => ({ key: s.key, label: s.label }))}
        selectedCount={isStandaloneTool ? session.selection.size : undefined}
        hasResults={hasResults}
      />
    );
  }, [toolView.hasResults, preview, session.running, session.selection.size, isStandaloneTool,
      toolId, ctrl, busy, phase, handleRun, run]);

  const pathPanels = useMemo(
    () => (
      <PathPanels
        config={ctrl.pathConfig[toolId] ?? emptyPathConfig}
        onChange={(c) => {
          ctrl.setPathConfig(toolId, c);
          // Pipeline views scan the same roots: mirror includes into the
          // run config's source_trees (first include = destination default).
          if (!isStandaloneTool && c.included.length > 0) {
            patch({ source_trees: c.included });
          }
        }}
        view={view}
        disabled={session.running}
      />
    ),
    [ctrl.pathConfig, toolId, ctrl.setPathConfig, session.running, isStandaloneTool, patch, view]
  );

  return (
    <AppShell
      sidebar={<ToolSidebar active={view} onSelect={setView} />}
      statusBar={statusBar}
      actionBar={actionBar}
      pathPanels={pathPanels}
    >
      {(view === "duplicates" || view === "organize") && (
        <SearchSettings open={settingsOpen} onToggle={() => setSettingsOpen((o) => !o)}>
          {view === "duplicates" ? (
            <DetectForm
              config={config}
              onPatch={patch}
              onScan={handleRun}
              busy={busy}
              configLocked={run.configLocked}
            />
          ) : (
            <>
              <OrganizeForm config={config} onPatch={patch} configLocked={run.configLocked} />
              <Convert defaultSource={config.source_trees[0] ?? ""} disabled={busy} />
              <Tools defaultRoot={config.source_trees[0] ?? ""} disabled={busy} />
            </>
          )}
        </SearchSettings>
      )}

      {resumable !== null && resumable.length > 0 && (
        <div className="resume-banner">
          <span>
            Interrupted scan found ({resumable[0].items} files fingerprinted) — resume without
            re-scanning?
          </span>
        <div className="convert-actions">
            <button type="button" className="primary" onClick={() => void resume(resumable[0])}>
              Resume
            </button>
            <button type="button" className="ghost" onClick={() => void discardCp(resumable[0].run_id)}>
              Discard
            </button>
          </div>
        </div>
      )}

      {view === "settings" ? (
        <Settings theme={theme} onTheme={setTheme} config={config} onApplyConfig={patch} />
      ) : view === "dedication" ? (
        <Dedication />
      ) : view === "history" ? (
        <section className="results">
          <div className="results-head">
            <h2>History & Undo</h2>
          </div>
          <HistoryView />
        </section>
      ) : isStandaloneTool ? (
        <ToolTable tool={toolId} ctrl={ctrl} />
      ) : view === "exif-remover" ? (
        <ExifView included={ctrl.pathConfig[toolId]?.included ?? []} disabled={busy} />
      ) : view === "converter" ? (
        <ConverterView included={ctrl.pathConfig[toolId]?.included ?? []} disabled={busy} />
      ) : view === "clean-tools" ? (
        <CleanToolsView included={ctrl.pathConfig[toolId]?.included ?? []} disabled={busy} />
      ) : view === "renamer" ? (
        <RenamerView included={ctrl.pathConfig[toolId]?.included ?? []} disabled={busy} />
      ) : view === "organize" ? (
        preview ? (
          <OrganizeTable run={run} />
        ) : (
          <div className="table-overlay">
            <img src="/media_org_logo.png" alt="" />
            <p className="empty-title">No move plan yet</p>
            <p>
              Run a <b>Scan</b> in the Duplicates view first, then review where files will go
              and <b>Move duplicates</b>.
            </p>
          </div>
        )
      ) : phase === "running" || phase === "executing" ? (
        <div className="table-overlay">
          <img src="/media_org_logo.png" alt="" />
          <p className="empty-title">Working…</p>
        </div>
      ) : preview ? (
        <DuplicatesTable run={run} />
      ) : (
        <div className="table-overlay">
          <img src="/media_org_logo.png" alt="" />
          <p className="empty-title">No results yet</p>
          <p>
            Add folders in <b>Included Paths</b> below (or drag them onto the window), then press{" "}
            <b>Scan</b> for a side-effect-free plan. Click any file to keep it instead of the
            auto-pick, then switch to <b>Organize</b> to move.
          </p>
        </div>
      )}

      {confirmMove !== null && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Confirm move"
          onClick={() => setConfirmMove(null)}
        >
          <div className="modal" onClick={(e) => e.stopPropagation()}>
            {confirmMove === "pipeline" ? (
              <>
                <h3>Move duplicates?</h3>
                <p className="muted">
                  Duplicates relocate to <code>dupes-found/</code>. Reversible via Undo.
                </p>
                <div className="modal-actions">
                  <button className="ghost" onClick={() => setConfirmMove(null)}>
                    Cancel
                  </button>
                  <button
                    className="primary"
                    onClick={() => {
                      setConfirmMove(null);
                      doMove();
                    }}
                  >
                    Move duplicates
                  </button>
                </div>
              </>
            ) : (
              <>
                <h3>
                  Move {session.selection.size} selected item
                  {session.selection.size === 1 ? "" : "s"}?
                </h3>
                <p className="muted">
                  Selected items relocate to <code>dupes-found/</code>. Reversible via Undo.
                </p>
                <div className="modal-actions">
                  <button className="ghost" onClick={() => setConfirmMove(null)}>
                    Cancel
                  </button>
                  <button
                    className="danger"
                    onClick={() => {
                      setConfirmMove(null);
                      void ctrl.quarantine();
                    }}
                  >
                    Move selected
                  </button>
                </div>
              </>
            )}
          </div>
        </div>
      )}
    </AppShell>
  );
}

const emptyPathConfig: PathConfig = {
  included: [],
  excluded: [],
  reference: [],
  minimalFileSize: 1,
  extensions: "",
  bigFilesN: 50,
};

export default function App() {
  return (
    <SessionProvider>
      <AppInner />
    </SessionProvider>
  );
}
