import { Cover, bytes } from "./LibraryPanels";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { Icon } from "./Icon";
import { games } from "./games";
import { rootKey } from "./library";

const KEY = "modpack-manager.stardew";
interface ComponentVersion { name: string; version: string | null }
export interface Farm {
  root: string;
  launcher: string;
  logistics: string | null;
  // Only a verified installation has a release version. Linking can leave gaps.
  version: string | null;
  components?: ComponentVersion[];
}
type Location = Pick<Farm, "root">;
export interface Review {
  writeBytes?: number;
  freeBytes?: number | null;
  version: string;
  components: { name: string; installed: string | null; target: string; changes: number }[];
  removals?: { id: string; version: string; folder: string; files: number }[];
  changes: number;
  fingerprint: string;
  launcher: string;
  backup: string | null;
}

export function readFarms(): Farm[] {
  try {
    const stored = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    const result: Farm[] = [];
    if (Array.isArray(stored)) {
      for (const f of stored) {
        if (f && ["root", "launcher"].every(k => typeof f[k] === "string" && f[k].trim())
          && ["logistics","version"].every(k => (typeof f[k] === "string" && f[k].trim()) || f[k] === null)
          && !result.some(item => rootKey(item.root) === rootKey(f.root))) {
          if (!Array.isArray(f.components) || !f.components.every((c: ComponentVersion) =>
            c && typeof c.name === "string" && (typeof c.version === "string" || c.version === null))) delete f.components;
          result.push(f);
        }
      }
    }
    return result;
  } catch { return []; }
}
export function storeFarms(farms: Farm[]) {
  localStorage.setItem(KEY, JSON.stringify(farms));
}

interface GroupProps {
  farms: Farm[];
  disabled: boolean;
  details(farm: Farm): void;
  manage(farm: Farm): void;
  remove(farm: Farm): void;
  openFolder(root: string): void;
}
export function useStardewRelease(farms: Farm[]) {
  const [stable,setStable] = useState<string>();
  const installed=farms.map(f => f.version ?? "linked").join(",");
  useEffect(() => {
    setStable(undefined);
    if (!installed) return;
    let active = true;
    const check = () => void invoke<string>("latest_stardew").then(version => {
      if (active) setStable(version);
    }).catch(() => { if (active) setStable(""); });
    check();
    const timer = window.setInterval(check, 30 * 60 * 1000);
    return () => { active = false; window.clearInterval(timer); };
  }, [installed]);
  return stable;
}

export function StardewGroup({ farms, disabled, details, manage, remove, openFolder, stable }: GroupProps & {stable?: string}) {
  if (!farms.length) return null;
  return <section aria-label="Stardew Valley">
    <h2 className="gameHeading">Stardew Valley <small>{farms.length}</small></h2>
    <div className="packGrid">{farms.map(farm => <article key={rootKey(farm.root)} className="packCard">
      <Cover game="stardew" tag={farm.version ? "SMAPI" : "Linked folder"}/>
      <div className="packBody">
        <div className="packTitleRow"><div><h2>{games.stardew.pack}</h2><p>{farm.root}</p></div>
          <details className="packMenu"><summary aria-label="Stardew pack options" className="iconButton"><Icon name="more" /></summary>
            <div className="menuPopover"><button onClick={() => openFolder(farm.root)}>Open folder</button>
              <button disabled={disabled} onClick={() => remove(farm)}>Remove from library</button></div>
          </details>
        </div>
        <p className="farmVersion">Simple Logistics {farm.logistics ?? (farm.components ? "not installed" : "· Check required")}</p>
        <small className="lastChecked">{farm.version ? "Last verified " + farm.version : farm.components ? "Linked folder · Changes needed" : "Check required"} · {stable === undefined ? "Checking…" : !stable ? "Check unavailable" : !farm.version ? "Latest " + stable : stable === farm.version ? "Matches latest release" : "Available " + stable}</small>
        <div className="packActions"><button className={!farm.version || (stable && stable !== farm.version) ? "primary" : "secondary"} disabled={disabled} onClick={() => manage(farm)}>{!farm.version ? "Review changes" : stable && stable !== farm.version ? "Review update" : "Check or repair"}</button>
          <button className="textButton" onClick={() => details(farm)}>Details →</button></div>
      </div>
    </article>)}</div>
  </section>;
}

interface WizardProps {
  initial?: Farm;
  linking: boolean;
  busy: boolean;
  setValidating(value: boolean): void;
  begin(root: string, title: string): boolean;
  end(): void;
  save(farm: Farm, detail: string, backup: string | null): void;
  failed(root: string, message: string): void;
  back(): void;
  close(): void;
  stage?(step:number):void;
}
export function StardewWizard({ initial, linking, busy, setValidating, begin, end, save, failed, back, close, stage }: WizardProps) {
  const [paths, setPaths] = useState<Location>(initial ?? {root:""});
  const [review, setReview] = useState<Review>();
  const [pending, setPending] = useState("");
  const [error, setError] = useState("");
  const [done, setDone] = useState<Review>();
  useEffect(() => {stage?.(done ? 5 : review ? 4 : 3);},[review,done,stage]);
  useEffect(() => {
    let active = true;
    if (!initial) void invoke<string | null>("stardew_defaults").then((root) => {
      if (active) setPaths(p => ({ root:p.root || root || "" }));
    }).catch(() => { /* Manual selection is always available. */ });
    return () => { active = false; };
  }, [initial]);
  async function choose(key: keyof Location) {
    try {
      const result = await open({directory:true, title:"Choose the Stardew Valley game folder"});
      if (typeof result === "string") {
        setPaths(previous => ({...previous,[key]:result}));
        setReview(undefined); setError("");
      }
    } catch (cause) { setError(String(cause)); }
  }
  function link() {
    if (!review || busy || pending) return;
    const logistics=review.components.find(c => c.name==="Simple Logistics");
    if (!review.components.length) { setError("The release contains no components."); return; }
    try {
      save({root:paths.root, launcher:review.launcher, version:review.changes ? null : review.version,
        logistics:logistics?.installed ?? null, components:review.components.map(c => ({name:c.name,version:c.installed}))},
        "Linked existing installation. No game files changed.",null);
      close();
    } catch { setError("Could not save this folder. Check free space and try again."); }
  }
  async function run() {
    const {root} = paths;
    if (busy || pending || !root) return;
    if (linking && review) { link(); return; }
    if (review && !begin(root, "Installing Stardew Valley pack")) return;
    setValidating(true); setPending(review ? "Installing and verifying files…" : "Checking game and pack files…"); setError("");
    try {
      const data = await invoke<Review>("stardew_pack", {root, expected:review?.fingerprint ?? null});
      if (!review) { setReview(data); return; }
      const logistics=data.components.find(c => c.name==="Simple Logistics");
      if (!data.components.length) throw new Error("The release contains no components.");
      setDone(data);
      try {
        save({root,version:data.version,launcher:data.launcher,logistics:logistics?.target ?? null,
          components:data.components.map(c => ({name:c.name, version:c.target === "Keep" ? c.installed : c.target}))},
          data.removals?.length ? "Retired to backup: " + data.removals.map(r => r.id).join(", ") : data.changes ? `Installed or repaired ${data.changes} files.` : "Verified all managed files.",data.backup);
      } catch {
        setError("The files are ready, but Manager could not save the library or activity. Check free space and add this folder again.");
      }
    } catch (cause) {
      setError(String(cause)); setReview(undefined);
      if (review) failed(root,String(cause));
    } finally {
      if (review) end();
      setPending(""); setValidating(false);
    }
  }
  if (done) return <>
    <p role="status">{done.changes ? "Installation complete." : "All managed files are current."}</p>
    {!!done.removals?.length && <p>Moved to backup: {done.removals.map(r => r.id).join(", ")}</p>}
    {error && <div role="alert" className="notice error">{error}</div>}
    <p>Start the game with SMAPI</p><code>{done.launcher}</code>
    {done.launcher.endsWith(".exe") && <><p>For Steam, use this launch option</p><code>"{done.launcher}" %command%</code></>}
    {done.backup && <><p>Backup folder</p><code>{done.backup}</code></>}
    <div className="dialogActions"><button className="primary" onClick={close}>View library</button></div>
  </>;
  return <>
    <p>{games.stardew.pack} · NsTut edition</p>
    {linking ? <p className="muted">Choose your Stardew Valley game folder. Manager checks the installed mods against the latest pack. Adding the folder leaves your files unchanged.</p> :
    <p className="muted">Close Stardew Valley first. Choose the game folder. Manager installs SMAPI if needed, then checks each mod listed in the stable pack.</p>}
    <div className="farmPicker">
      <div><strong>Game folder</strong><code>{paths.root || "Stardew Valley"}</code></div>
      <button className="secondary" disabled={!!pending} onClick={() => void choose("root")}>Choose folder</button>
    </div>
    {initial && rootKey(initial.root) !== rootKey(paths.root) &&
      <p>Confirming will replace the previous folder in your library. Its files will stay in place.</p>}
    {error && <div role="alert" className="notice error">{error}</div>}
    {review && !linking && review.writeBytes !== undefined && <p>{bytes(review.writeBytes)} of file changes{review.freeBytes != null && " · " + bytes(review.freeBytes) + " available"}. Allow extra space for backups.</p>}
    {review && <><p>Stable release · {review.version}</p><ul className="farmReview">{review.components.map(c => <li key={c.name}><span>{c.name}</span>
      <span>{c.installed ?? "Missing"}{c.target !== "Keep" && c.installed !== c.target ? " → " + c.target : ""}{c.changes && c.installed === c.target ? " · Repair" : ""}</span></li>)}</ul>
      {!!review.removals?.length && <div className="notice">
        <strong>{linking ? "Retired mods (no changes while linking)" : "Remove from Mods and back up with settings"}</strong>
        <ul>{review.removals.map(r => <li key={r.folder}>{r.id} {r.version} ({r.files} files)<code>{r.folder}</code></li>)}</ul>
      </div>}
      <p>{linking && review.changes ? "Some files need attention. Review changes from your library when you’re ready." : review.changes ? `${review.changes} files will change. Replaced files are backed up outside Mods.` : "All managed files match this release."}</p>
      {["OhoDavi portraits","Penny portraits & sprites"].every(name => review.components.some(c => c.name === name)) &&
        <p className="muted">The Penny patch handles portraits and sprites. OhoDavi’s Penny option stays disabled.</p>}</>}
    {pending && <p role="status">{pending}</p>}
    <div className="dialogActions"><button className="textButton" disabled={!!pending} onClick={() => { if (review) { setReview(undefined); setError(""); } else back(); }}>{initial && !review ? "Cancel" : "Back"}</button>
      <button className="primary" disabled={busy || !!pending || !paths.root || !!(linking && initial && rootKey(initial.root)===rootKey(paths.root))} onClick={() => void run()}>
        {!review ? "Review pack" : linking ? (initial ? "Change folder" : "Add installation") : review.changes ? (initial ? "Apply changes" : "Install pack") : initial ? "Finish check" : "Add installation"}
      </button></div>
  </>;
}
