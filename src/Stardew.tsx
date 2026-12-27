import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { Icon } from "./Icon";
import { rootKey } from "./library";

const KEY = "modpack-manager.stardew";
export interface Farm { root: string; launcher: string; logistics: string; version: string }
type Location = Pick<Farm, "root">;
interface Review {
  version: string;
  components: { name: string; installed: string | null; target: string; changes: number }[];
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
        if (f && ["root", "launcher", "logistics", "version"].every(k => typeof f[k] === "string" && f[k].trim())
          && !result.some(item => rootKey(item.root) === rootKey(f.root))) result.push(f);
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
  manage(farm: Farm): void;
  remove(farm: Farm): void;
  openFolder(root: string): void;
}
export function StardewGroup({ farms, disabled, manage, remove, openFolder }: GroupProps) {
  const [stable,setStable] = useState<string>();
  const installed=farms.map(f => f.version).join(",");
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
  if (!farms.length) return null;
  return <section aria-label="Stardew Valley">
    <h2 className="gameHeading">Stardew Valley <small>{farms.length}</small></h2>
    <div className="packGrid">{farms.map(farm => <article key={rootKey(farm.root)} className="packCard">
      <div className="packCover valleyCover"><div className="packMonogram">Stardew Valley<span>NsTut edition</span></div><span className="coverTag">SMAPI · 4 mods</span></div>
      <div className="packBody">
        <div className="packTitleRow"><div><h2>Portraits &amp; Logistics</h2><p>{farm.root}</p></div>
          <details className="packMenu"><summary aria-label="Stardew pack options" className="iconButton"><Icon name="more" /></summary>
            <div className="menuPopover"><button onClick={() => openFolder(farm.root)}>Open folder</button>
              <button disabled={disabled} onClick={() => remove(farm)}>Remove from library</button></div>
          </details>
        </div>
        <p className="farmVersion">Simple Logistics {farm.logistics}</p>
        <small className="lastChecked">Last verified {farm.version} · {stable === undefined ? "Checking…" : !stable ? "Check unavailable" : stable === farm.version ? "Matches latest release" : "Available " + stable}</small>
        <div className="packActions"><button className="secondary" disabled={disabled} onClick={() => manage(farm)}>{stable && stable !== farm.version ? "Review update" : "Check or repair"}</button>
          <button className="textButton" onClick={() => openFolder(farm.root)}>Open folder</button></div>
      </div>
    </article>)}</div>
  </section>;
}

interface WizardProps {
  initial?: Farm;
  busy: boolean;
  setValidating(value: boolean): void;
  begin(root: string, title: string): boolean;
  end(): void;
  save(farm: Farm, detail: string, backup: string | null): void;
  failed(root: string, message: string): void;
  back(): void;
  close(): void;
}
export function StardewWizard({ initial, busy, setValidating, begin, end, save, failed, back, close }: WizardProps) {
  const [paths, setPaths] = useState<Location>(initial ?? {root:""});
  const [review, setReview] = useState<Review>();
  const [pending, setPending] = useState("");
  const [error, setError] = useState("");
  const [done, setDone] = useState<Review>();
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
  async function run() {
    const {root} = paths;
    if (busy || pending || !root) return;
    if (review && !begin(root, "Installing Stardew Valley pack")) return;
    setValidating(true); setPending(review ? "Installing and verifying files…" : "Checking game and pack files…"); setError("");
    try {
      const data = await invoke<Review>("stardew_pack", {root, expected:review?.fingerprint ?? null});
      if (!review) { setReview(data); return; }
      const logistics=data.components.find(c => c.name==="Simple Logistics");
      if (!logistics) throw new Error("The release does not declare Simple Logistics.");
      setDone(data);
      try {
        save({root,version:data.version,launcher:data.launcher,logistics:logistics.target},
          data.changes ? `Installed or repaired ${data.changes} files.` : "Verified all managed files.",data.backup);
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
    {error && <div role="alert" className="notice error">{error}</div>}
    <p>Start the game with SMAPI</p><code>{done.launcher}</code>
    {done.launcher.endsWith(".exe") && <><p>For Steam, use this launch option</p><code>"{done.launcher}" %command%</code></>}
    {done.backup && <><p>Backup folder</p><code>{done.backup}</code></>}
    <div className="dialogActions"><button className="primary" onClick={close}>View my packs</button></div>
  </>;
  return <>
    <p>Portraits &amp; Logistics · NsTut edition</p>
    <p className="muted">Close Stardew Valley first. Choose the game folder. Manager downloads Content Patcher, OhoDavi portraits, the Penny patch and Simple Logistics. It checks SMAPI against the official installer.</p>
    <div className="farmPicker">
      <div><strong>Game folder</strong><code>{paths.root || "Stardew Valley"}</code></div>
      <button className="secondary" disabled={!!pending} onClick={() => void choose("root")}>Choose folder</button>
    </div>
    {initial && rootKey(initial.root) !== rootKey(paths.root) &&
      <p>Confirming will replace the previous folder in your library. Its files will stay in place.</p>}
    {error && <div role="alert" className="notice error">{error}</div>}
    {review && <><p>Stable release · {review.version}</p><ul className="farmReview">{review.components.map(c => <li key={c.name}><span>{c.name}</span>
      <span>{c.installed ?? "Missing"}{c.target !== "Keep" && c.installed !== c.target ? " → " + c.target : ""}{c.changes && c.installed === c.target ? " · Repair" : ""}</span></li>)}</ul>
      <p>{review.changes ? `${review.changes} files will change. Replaced files are backed up outside Mods.` : "All managed files match this release."}</p>
      <p className="muted">The Penny patch handles portraits and sprites. OhoDavi’s Penny option stays disabled.</p></>}
    {pending && <p role="status">{pending}</p>}
    <div className="dialogActions"><button className="textButton" disabled={!!pending} onClick={back}>Back</button>
      <button className="primary" disabled={busy || !!pending || !paths.root} onClick={() => void run()}>
        {!review ? "Review pack" : review.changes ? (initial ? "Apply changes" : "Install pack") : initial ? "Finish check" : "Add installation"}
      </button></div>
  </>;
}
