import { invoke } from "@tauri-apps/api/core";
import { Backups, Cover, Discover, Filters, Locations, Progress, bytes, descriptions, type Job } from "./LibraryPanels";
import { Landscape } from "./Landscape";
import { useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { StardewGroup, StardewWizard, readFarms, storeFarms, useStardewRelease, type Farm, type Review } from "./Stardew";
import { games, gameIds, type Game } from "./games";
import { tfgApi } from "./api";
import { APP_UPDATE_INTERVAL_MS, ROOT_KEY } from "./channel";
import { shouldNotifyAppUpdate } from "./appUpdate";
import { Icon } from "./Icon";
import { ACTIVITY_KEY, PACKS_KEY, readActivity, readLibrary, rememberPack, rootKey, type ActivityEntry } from "./library";
import type { FreshInstallPlan, FreshInstallResult, PatchProgress, PatchState, PatchPlan, TfgPlanResponse } from "./types";

type Page = "discover" | "downloads" | "packs" | "activity" | "settings" | "details";
type Tab = "changes" | "backups" | "settings" | "overview" | "mods" | "history";
type WizardStep = "actions" | "stardew" | "linkFarm" | "choose" | "existing" | "location" | "review" | "installing" | "finish";
interface PackView { data?: TfgPlanResponse; state?: PatchState | null; checkedAt?: string; error?: string; verifying?: boolean }
const POLL_INTERVAL = 30 * 60 * 1000;
const errorMessage = (error: unknown) => error instanceof Error ? error.message : String(error);
const dateLabel = (value?: string | null) => value ? new Date(value).toLocaleString() : "Not checked yet";
function packLabel(root: string, game: Game = "minecraft") {
 const parts = root.replace(/\\/g, "/").replace(/\/+$/, "").split("/");
 const leaf = parts.pop();
 return game === "minecraft" && (leaf === ".minecraft" || leaf === "minecraft") ? parts.pop() || games[game].pack : leaf || games[game].pack;
}
function save(key: string, value: unknown) { localStorage.setItem(key, JSON.stringify(value)); }

export default function App() {
 const [farms, setFarms] = useState(readFarms);
 const stableFarm = useStardewRelease(farms);
 const [farmRoot, setFarmRoot] = useState<string>();
 const detailFarm = farms.find(f => f.root === farmRoot);
 const [selectedFarm, setSelectedFarm] = useState<Farm>();
 function recordCommittedFarms(next: Farm[]) {
  setFarms(next);
  try { storeFarms(next); setLibraryWarning(false); }
  catch { setLibraryWarning(true); }
 }
 function updateFarms(next: Farm[]) {
  storeFarms(next);
  setLibraryWarning(false);
  setFarms(next);
 }
 const [packs, setPacks] = useState(() => readLibrary(localStorage));
 const [selectedRoot, setSelectedRoot] = useState(() => localStorage.getItem(ROOT_KEY) ?? "");
 const [filter,setFilter]=useState<Game|"all">("all");
 const [search,setSearch]=useState("");
 const [activityQuery,setActivityQuery]=useState("");
 const [compact,setCompact]=useState(()=>localStorage.getItem("manager.density")==="compact");
 const [jobs,setJobs]=useState<Job[]>([]);
 const [batch,setBatch]=useState<"idle"|"checking"|"review"|"running">("idle");
 const [reviewError,setReviewError]=useState("");
 const [stopAfter,setStopAfter]=useState(false);
 const stop=useRef(false);
 const [farmStage,setFarmStage]=useState(3);
 const [toast,setToast]=useState("");
 const [launching,setLaunching]=useState(false);
 const [confirmLaunch,setConfirmLaunch]=useState(false);
 useEffect(()=>{ if(!toast)return; const t=setTimeout(()=>setToast(""),4200); return ()=>clearTimeout(t); },[toast]);
 const [page, setPage] = useState<Page>("packs");
 const [tab, setTab] = useState<Tab>("overview");
 const [views, setViews] = useState<Record<string, PackView>>({});
 const [loading, setLoading] = useState<string[]>([]);
 const [activity, setActivity] = useState(() => readActivity(localStorage));
 const [libraryWarning,setLibraryWarning]=useState(false);
 const [error, setError] = useState("");
 const [progress, setProgress] = useState<PatchProgress | null>(null);
 const [operation, setOperation] = useState<{ root: string; title: string; game: Game; started:number } | null>(null);
 const operationRef = useRef<typeof operation>(null);
 const generations = useRef<Record<string, number>>({});
 const [wizardOpen, setWizardOpen] = useState(false);
 const [game, setGame] = useState<Game>("minecraft");
 const [step, setStep] = useState<WizardStep>("choose");
 const [folder, setFolder] = useState("");
 const [replaceRoot, setReplaceRoot] = useState<string | undefined>();
 const [wizardError, setWizardError] = useState("");
 const [validating, setValidating] = useState(false);
 const [installPlan, setInstallPlan] = useState<FreshInstallPlan | null>(null);
 const [installed, setInstalled] = useState<FreshInstallResult | null>(null);
 const dialog = useRef<HTMLDialogElement>(null);
 const [query, setQuery] = useState("");
 const [appVersion, setAppVersion] = useState("…");
 const [appUpdate, setAppUpdate] = useState<Update | null>(null);
 const appCheckGeneration = useRef(0);
 const [appChecking, setAppChecking] = useState(false);
 const [appChecked, setAppChecked] = useState(false);
 const [appCheckFailed, setAppCheckFailed] = useState(false);
 const [appInstalling, setAppInstalling] = useState(false);
 const appInstallingRef = useRef(false);
 const [appUpdateStatus, setAppUpdateStatus] = useState("");
 const [showUpdateToast, setShowUpdateToast] = useState(false);
 const notifiedAppVersion = useRef<string | null>(null);
 const busy = Boolean(operation) || appInstalling || batch !== "idle" || launching;
 const selectedPack = packs.find((pack) => rootKey(pack.root) === rootKey(selectedRoot));
 const view = views[rootKey(selectedRoot)];
 const tfg = view?.data;
 const packRoots = packs.map((pack) => pack.root).join("\n");

 useEffect(() => {
  try { save(PACKS_KEY, packs); } catch { setError("Your pack list could not be saved. Check free disk space."); }
 }, [packs]);
 useEffect(() => {
  try { save(ACTIVITY_KEY, activity); } catch { setError("Activity could not be saved. Check free disk space."); }
 }, [activity]);
 useEffect(() => {
  const subscription = listen<PatchProgress>("patch-progress", (event) => {
   if (operationRef.current?.game === "minecraft") setProgress(event.payload);
  });
  return () => { void subscription.then((unlisten) => unlisten(), () => {}); };
 }, []);
 useEffect(() => {
  void getVersion().then(setAppVersion).catch(() => setAppVersion("unknown"));
  void checkAppUpdater(true);
  const timer = window.setInterval(() => void checkAppUpdater(true), APP_UPDATE_INTERVAL_MS);
  return () => { ++appCheckGeneration.current; window.clearInterval(timer); };
 }, []);
 useEffect(() => () => { void appUpdate?.close().catch(() => {}); }, [appUpdate]);
 useEffect(() => {
  const roots = packRoots ? packRoots.split("\n") : [];
  for (const root of roots) void refreshPack(root, true);
  const timer = window.setInterval(() => {
   if (!operationRef.current && !appInstallingRef.current) {
    for (const root of roots) void refreshPack(root, true);
   }
  }, POLL_INTERVAL);
  return () => window.clearInterval(timer);
 }, [packRoots]);
 useEffect(() => {
  if (wizardOpen && !dialog.current?.open) dialog.current?.showModal();
  if (!wizardOpen && dialog.current?.open) dialog.current?.close();
  if (wizardOpen && step === "choose") dialog.current?.querySelector<HTMLElement>("#wizard-title")?.focus();
 }, [wizardOpen, step]);

 function log(root: string, title: string, status: ActivityEntry["status"], detail: string, backupPath?: string | null, game?: Game) {
  const entry: ActivityEntry = { id: crypto.randomUUID(), root, title, status, game: game ?? (root ? "minecraft" : undefined),
   at: new Date().toISOString(), detail: detail.slice(0, 8000), backupPath };
  setActivity((previous) => [entry, ...previous].slice(0, 200));
 }
 function selectPack(root: string, showDetails = false) {
  setFarmRoot(undefined);
  setSelectedRoot(root);
  localStorage.setItem(ROOT_KEY, root);
  setTab("overview");
  setQuery("");
  if (showDetails) setPage("details");
 }
 function remember(root: string, state: PatchState | null, previousRoot?: string) {
  setPacks((previous) => rememberPack(previous, root, state, previousRoot));
 }
 async function refreshPack(root: string, silent: boolean) {
  if (operationRef.current || appInstallingRef.current) return;
  const key = rootKey(root);
  const generation = (generations.current[key] ?? 0) + 1;
  generations.current[key] = generation;
  setLoading((previous) => [...new Set([...previous, key])]);
  try {
   const [data, state] = await Promise.all([tfgApi.plan(root), tfgApi.state(root)]);
   if (generations.current[key] !== generation) return;
   setViews((previous) => ({ ...previous, [key]: { data, state, checkedAt: new Date().toISOString() } }));
   remember(root, state);
   if (!silent) log(root, "Checked for updates", "success",
    data.plan.items.length ? `${data.patchVersion} is available. ${data.plan.items.length} changes.` : "Your pack is up to date.");
  } catch (cause) {
   if (generations.current[key] !== generation) return;
   const message = errorMessage(cause);
   setViews((previous) => ({ ...previous, [key]: { state: previous[key]?.state, error: message } }));
   if (!silent) log(root, "Update check failed", "error", message);
  } finally {
   if (generations.current[key] === generation) setLoading((previous) => previous.filter((item) => item !== key));
  }
 }
 function invalidateCheck(root: string) {
  const key = rootKey(root);
  generations.current[key] = (generations.current[key] ?? 0) + 1;
  setLoading((previous) => previous.filter((item) => item !== key));
 }
 function beginOperation(root: string, title: string, game: Game = "minecraft") {
  if (operationRef.current || appInstallingRef.current) return false;
  const next = { root, title, game, started:Date.now() };
  operationRef.current = next;
  setOperation(next);
  setProgress(null);
  setError("");
  if (game === "minecraft") invalidateCheck(root);
  return true;
 }
 function finishOperation() { operationRef.current = null; setOperation(null); setProgress(null); }
 async function apply(root: string, expectedVersion: string, reviewed: PatchPlan) {
  if (batch==="idle" && loading.includes(rootKey(root))) return;
  if (!beginOperation(root, "Updating TFG")) return;
  try {
   const result = await tfgApi.apply(root, expectedVersion, reviewed);
   remember(root, result.state);
   if(batch==="idle")setToast("TerraFirmaGreg updated");
   // The completed plan describes the old files. Only a fresh check can offer
   // another update or repair, or confirm that the installation is current.
   setViews((previous) => ({ ...previous, [rootKey(root)]: { state: result.state, verifying: true } }));
   log(root, `Updated to ${result.state.manifestVersion}`, "success",
    [`${result.changedPaths} files changed.`,...(reviewed.items.map(item=>item.path))].join("\n"),result.backupPath);
   return true;
  } catch (cause) {
   const message = errorMessage(cause);
   setError("The update failed. See Activity for details.");
   log(root, "TFG update failed", "error", message);
   return false;
  } finally {
   finishOperation();
   await refreshPack(root, true);
  }
 }
 async function openFolder(root: string) {
  try { await tfgApi.openFolder(root); } catch (cause) { setError(errorMessage(cause)); }
 }
 function startWizard(mode: WizardStep = "choose", oldRoot?: string) {
  if (busy) return;
  setSelectedFarm(undefined); setFarmStage(3);
  if (mode !== "choose") setGame(mode === "stardew" ? "stardew" : "minecraft");
  setFolder(oldRoot ?? ""); setStep(mode); setReplaceRoot(oldRoot);
  setWizardError(""); setInstallPlan(null); setInstalled(null); setWizardOpen(true);
 }
 async function browseFolder() {
  try {
   const selected = await open({ directory: true, multiple: false,
    title: step === "existing" ? "Select the game folder inside your TFG instance" : "Choose where to create the TFG folder" });
   if (typeof selected === "string") { setFolder(selected); setInstallPlan(null); setWizardError(""); }
  } catch (cause) { setWizardError(errorMessage(cause)); }
 }
 async function validateFolder() {
  if (validating || busy || !folder.trim()) return;
  setValidating(true); setWizardError("");
  try {
   if (step === "existing") {
    const root = folder.trim();
    const [data, state] = await Promise.all([tfgApi.plan(root), tfgApi.state(root)]);
    // A replaced folder must not be re-added by a check that began earlier.
    invalidateCheck(root);
    if (replaceRoot) invalidateCheck(replaceRoot);
    remember(root, state, replaceRoot);
    setViews((previous) => ({ ...previous, [rootKey(root)]: { data, state, checkedAt: new Date().toISOString() } }));
    clearSearch();selectPack(root, true); setWizardOpen(false);
   } else {
    setInstallPlan(await tfgApi.installPlan(folder.trim())); setStep("review");
   }
  } catch (cause) { setWizardError(errorMessage(cause)); } finally { setValidating(false); }
 }
 async function freshInstall() {
  let completedRoot: string | undefined;
  if (!installPlan || !beginOperation(installPlan.destination, "Installing TFG")) return;
  setStep("installing"); setWizardError("");
  try {
   const result = await tfgApi.install(installPlan.destination, installPlan.version);
   setInstalled(result); setStep("finish"); completedRoot = result.minecraftRoot;
   const state = await tfgApi.state(result.minecraftRoot).catch(() => null);
   remember(result.minecraftRoot, state);
   log(result.minecraftRoot, `Installed TFG ${result.version}`, "success",
    `Import ${result.archivePath} through Prism Launcher → Add Instance → Import. After importing, add the playable instance's game folder to Manager.`, null);
  } catch (cause) {
   const message = errorMessage(cause); setWizardError(message); setStep("review");
   log(installPlan.destination, "TFG installation failed", "error", message);
   setError("The installation failed. See Activity for details.");
  } finally { finishOperation(); if (completedRoot) await refreshPack(completedRoot, true); }
 }
 async function checkAppUpdater(silent: boolean) {
  if (appInstallingRef.current) return;
  const generation = ++appCheckGeneration.current;
  if (!silent) { setAppChecking(true); setAppUpdateStatus(""); }
  try {
   const update = await check({ timeout: 15_000 });
   if (generation !== appCheckGeneration.current) {
    await update?.close().catch(() => {});
    return;
   }
   setAppUpdate(update); setAppChecked(true); setAppCheckFailed(false);
   if (update) {
    if (shouldNotifyAppUpdate(update.version, notifiedAppVersion.current)) setShowUpdateToast(true);
    notifiedAppVersion.current = update.version;
    if (!silent) setAppUpdateStatus(`Modpack Manager ${update.version} is available.`);
   } else { setShowUpdateToast(false); if (!silent) setAppUpdateStatus("Modpack Manager is up to date."); }
  } catch (cause) {
   if (generation !== appCheckGeneration.current) return;
   setAppChecked(true); setAppCheckFailed(true);
   if (!silent) setAppUpdateStatus("Check failed: " + errorMessage(cause));
  } finally { if (generation === appCheckGeneration.current) setAppChecking(false); }
 }
 async function installAppUpdate() {
  if (!appUpdate || wizardOpen || appChecking || operationRef.current || appInstallingRef.current) return;
  ++appCheckGeneration.current;
  appInstallingRef.current = true; setAppInstalling(true); setShowUpdateToast(false);
  const downloadStart=Date.now();
  setAppUpdateStatus(`Downloading Modpack Manager ${appUpdate.version}…`);
  let downloaded = 0; let total = 0;
  try {
   await appUpdate.downloadAndInstall((event) => {
    if (event.event === "Started") total = event.data.contentLength ?? 0;
    if (event.event === "Progress") {
     downloaded += event.data.chunkLength;
     const speed=downloaded/Math.max(1,(Date.now()-downloadStart)/1000);
     setAppUpdateStatus("Downloading app update · "+bytes(speed)+"/s"+(total && speed ? " · "+Math.round(downloaded/total*100)+"% · "+Math.max(0,Math.ceil((total-downloaded)/speed))+"s left":""));
    }
    if (event.event === "Finished") setAppUpdateStatus("Update installed. Restarting…");
   });
   await relaunch();
  } catch (cause) {
   setAppUpdateStatus("Update failed: " + errorMessage(cause));
   log("", "Manager update failed", "error", errorMessage(cause));
   appInstallingRef.current = false; setAppInstalling(false);
  }
 }
 function packStatus(root: string) {
  if (operation?.game === "minecraft" && rootKey(operation.root) === rootKey(root)) return operation.title;
  const next = views[rootKey(root)];
  if (next?.verifying) return "Verifying installation…";
  if (loading.includes(rootKey(root))) return "Checking…";
  if (next?.error) return "Check unavailable";
  if (!next?.data) return "Not checked yet";
  if (!next.data.plan.items.length) return "Up to date";
  return next.data.plan.alreadyApplied ? "Repair available" : "Update available";
 }
 function activityGame(entry: ActivityEntry) {
  return entry.game === "stardew" || (!entry.game && entry.title === "Stardew Valley") ? "stardew" : "minecraft";
 }
 const detailGame = detailFarm ? games.stardew : games.minecraft;
 const title = page === "discover" ? "Discover" : page === "downloads" ? "Downloads" : page === "packs" ? "My packs" : page === "activity" ? "Activity" : page === "settings" ? "Settings" : `${detailGame.name} · ${detailGame.pack}`;
 const filteredMods = tfg?.mods.filter((mod) => `${mod.name} ${mod.version} ${mod.source}`.toLowerCase().includes(query.toLowerCase())) ?? [];
 const packHistory = activity.filter((entry) => activityGame(entry) === "minecraft" && rootKey(entry.root) === rootKey(selectedRoot));
 function historyList(entries: ActivityEntry[]) {
  return entries.length ? <div className="activityList">{entries.map((entry) => <article className="activityEntry" key={entry.id}>
   <span className={`eventMark ${entry.status}`}>{entry.status === "success" ? <Icon name="check" /> : "!"}</span>
   <div><strong>{entry.title}</strong><p>{entry.root ? games[activityGame(entry)].name + " · " + packLabel(entry.root, activityGame(entry)) + " · " : ""}{dateLabel(entry.at)}</p>
    <details><summary>Details</summary><p className="eventDetail">{entry.detail}</p>
     {entry.backupPath && <p>Recovery backup: <code>{entry.backupPath}</code></p>}</details>
   </div>
  </article>)}</div> : <div className="emptyState compactEmpty"><Icon name="activity" /><h3>No activity yet</h3><p>Completed updates and any problems will appear here.</p></div>;
 }
 const farmMods = (detailFarm?.components ?? [{name:"Simple Logistics",version:detailFarm?.logistics}])
  .filter(mod => mod.name.toLowerCase().includes(query.trim().toLowerCase()));
 const detailId:Game=detailFarm?"stardew":"minecraft";
 const detailRoot=detailFarm?.root ?? selectedRoot;
 const detailHistory=activity.filter(e=>activityGame(e)===detailId && rootKey(e.root)===rootKey(detailRoot));
 const matches=(id:Game,root:string)=>(filter==="all" || filter===id) &&
  [games[id].name,games[id].pack,root,id==="minecraft"?"TFG":"SMAPI Penny Simple Logistics"].join(" ").toLowerCase().includes(search.trim().toLowerCase());
 const visiblePacks=packs.filter(p=>matches("minecraft",p.root));
 const visibleFarms=farms.filter(f=>matches("stardew",f.root));
 const updates:Job[]=[];
 for(const pack of visiblePacks){
  const data=views[rootKey(pack.root)]?.data;
  if(data?.plan.items.length && !data.plan.alreadyApplied && packStatus(pack.root)==="Update available")
   updates.push({game:"minecraft",root:pack.root,version:data.patchVersion,count:data.plan.items.length});
 }
 for(const farm of visibleFarms)if(farm.version && stableFarm && farm.version!==stableFarm)
  updates.push({game:"stardew",root:farm.root,version:stableFarm,count:0});
 function clearSearch(){setFilter("all");setSearch("");}
 function chooseGame(id:Game){
  startWizard();setGame(id);setStep("actions");
 }
 function manageFarm(farm:Farm){startWizard("stardew");setSelectedFarm(farm);}
 async function reviewUpdates(){
  if(busy || !updates.length)return;
  setPage("downloads");setBatch("checking");setReviewError("");setJobs([]);setError("");
  const plans:Job[]=[];
  try {
   for(const job of updates){
    if(job.game==="minecraft"){
     const {patchVersion,plan}=await tfgApi.plan(job.root);
     if(patchVersion!==job.version || plan.alreadyApplied || !plan.items.length)throw new Error("Minecraft files or release changed. Check for updates again.");
     plans.push({...job,reviewed:plan,count:plan.items.length,notes:[...plan.warnings,...plan.items.map(item=>item.path+" · "+item.detail)]});continue;
    }
    const review=await invoke<Review>("stardew_pack",{root:job.root,expected:null});
    if(review.version!==job.version || !review.fingerprint)throw new Error("Release changed. Check this pack again.");
    plans.push({...job,count:review.changes,fingerprint:review.fingerprint,notes:review.components.map(c=>c.name+" · "+(c.installed??"Missing")+(c.target==="Keep"?"":" → "+c.target))});
   }
   setJobs(plans);setBatch("review");
  }catch(e){setReviewError("Could not prepare updates. "+errorMessage(e));setBatch("idle");}
 }
 async function runQueue(){
  if(batch!=="review" || operationRef.current || appInstallingRef.current)return;
  setBatch("running");setStopAfter(false);stop.current=false;
  let completed=0;
  let currentFarms=farms;
  try {
   for(const job of jobs){
    if(stop.current)break;
    const {root,game,version}=job;
    if(game==="minecraft"){
     if(!job.reviewed || !await apply(root,version,job.reviewed))break;
    }else{
     if(!job.fingerprint || !beginOperation(root,"Updating Portraits & Logistics",game))break;
     try{
      const data=await invoke<Review>("stardew_pack",{root,expected:job.fingerprint});
      const logistics=data.components.find(c=>c.name==="Simple Logistics");
      if(!logistics)throw new Error("Missing Simple Logistics metadata.");
      const updated={root,version:data.version,launcher:data.launcher,logistics:logistics.target,
       components:data.components.map(c=>({name:c.name,version:c.target==="Keep"?c.installed:c.target}))};
      currentFarms=currentFarms.map(f=>rootKey(f.root)===rootKey(root)?updated:f);
      log(root,"Updated Portraits & Logistics","success",data.changes+" files changed.",data.backup,game);
      recordCommittedFarms(currentFarms);
     }catch(e){log(root,"Stardew update failed","error",errorMessage(e),null,game);setError(errorMessage(e));break;}
     finally{finishOperation();}
    }
    completed++;setJobs(prev=>prev.slice(1));
   }
  }finally{
   setBatch("idle");setJobs([]);setToast(completed+" of "+jobs.length+" updates completed");
  }
 }
 async function snapshot(id:string|null){
  if(busy || !beginOperation(detailRoot,id?"Restoring snapshot":"Creating snapshot",detailId))return;
  try{
   const path=await invoke<string>("change_snapshot",{game:detailId,root:detailRoot,restore:id});
   log(detailRoot,id?"Restored snapshot":"Created snapshot","success",id?"Safety copy saved.":"Verified snapshot.",path,detailId);
   if(id && detailFarm)recordCommittedFarms(farms.map(f=>f===detailFarm?{...f,version:null,logistics:null,components:undefined}:f));
   setToast(id?"Snapshot restored. Check the pack before playing.":"Snapshot created");
  }catch(e){setError(errorMessage(e));throw e;}
  finally{finishOperation();if(id && !detailFarm)await refreshPack(detailRoot,true);}
 }
 async function play(){
  if(busy)return;
  setLaunching(true);setConfirmLaunch(false);
  try {await invoke("launch_game",{game:detailId,root:detailRoot});setToast("Launcher started");}
  catch(e){setError(errorMessage(e));}finally{setLaunching(false);}
 }
 useEffect(()=>{setConfirmLaunch(false);},[detailRoot,page,tab]);
 const wizardStage=step==="choose"?1:step==="actions"?2:step==="finish"?5:step==="review"||step==="installing"?4:step==="linkFarm"||step==="stardew"?farmStage:3;
 const packTabs = <div className="tabs" role="tablist" aria-label="Pack details">{(["overview", "mods", "changes", "history", "backups", "settings"] as const).map((next) => <button role="tab" id={`tab-${next}`} aria-controls={`panel-${next}`} aria-selected={tab === next} className={tab === next ? "active" : ""} key={next} onClick={() => setTab(next)}>{next === "overview" ? "Overview" : next === "mods" ? "Mods" : next==="changes"?"Changelog":next==="settings"?"Pack settings":next==="backups"?"Backups":"Update history"}</button>)}</div>;
 const sharedTabs=<>
  {tab==="changes" && <section className="panel"><h2>Changelog</h2>
   {detailFarm ? <>
    <p>Installed pack · {detailFarm.version ?? "Check required"}<br/>Latest release · {stableFarm || "Unavailable"}</p>
    <button className="secondary" disabled={busy} onClick={()=>manageFarm(detailFarm)}>Check component changes</button>
   </> : tfg ? <>
    <h3>Latest release · {tfg.patchVersion}</h3>
    {!tfg.plan.items.length && <p>No pending file changes.</p>}
    {tfg.plan.items.map((item,i)=><div key={i}><code>{item.path}</code><p>{item.detail}</p></div>)}
   </> : <p>Check for updates to load changes.</p>}
   <h3>Applied changes</h3>{historyList(detailHistory.filter(e=>e.status==="success" && !e.title.includes("Checked")))}
  </section>}
  {tab==="backups" && <Backups key={detailId+detailRoot} game={detailId} root={detailRoot} entries={detailHistory} busy={busy} open={openFolder} change={snapshot}/>}
  {tab==="settings" && <div className="panel detailStack"><h2>Pack settings</h2>
   <p>{detailGame.name} · Stable channel</p><code>{detailRoot}</code>
   <div className="actions">
    <button className="secondary" onClick={()=>void openFolder(detailRoot)}>Open folder</button>
    <button className="secondary" disabled={busy} onClick={()=>detailFarm?manageFarm(detailFarm):startWizard("existing",detailRoot)}>Change folder</button>
    <button className="textButton" disabled={busy} onClick={()=>{
     if(!window.confirm("Remove this installation from My packs? Your files will stay on disk."))return;
     try{
      if(detailFarm)updateFarms(farms.filter(f=>f!==detailFarm));
      else{invalidateCheck(detailRoot);localStorage.removeItem(ROOT_KEY);setSelectedRoot("");setPacks(prev=>prev.filter(p=>rootKey(p.root)!==rootKey(detailRoot)));}
      setPage("packs");clearSearch();setToast("Removed from library");
     }catch(e){setError(errorMessage(e));}
    }}>Remove from library</button>
   </div></div>}
 </>;
 const banner=<div className="detailBanner"><Landscape game={detailId}/><div>
  <small>{detailGame.name} · NsTut edition</small><p>{descriptions[detailId]}</p>
  <button className="primary" disabled={busy} onClick={()=>setConfirmLaunch(true)}><Icon name="play"/>Play</button>
 </div></div>;
 const launchPrompt=confirmLaunch && <div className="panel confirmBox"><strong>Launch with {detailFarm?"SMAPI":"Prism Launcher"}?</strong>
  <p>Only launch a game and mods you trust.</p><code>{detailRoot}</code>
  <div className="actions"><button className="secondary" onClick={()=>setConfirmLaunch(false)}>Cancel</button>
  <button className="primary" disabled={busy} onClick={()=>void play()}>Launch game</button></div></div>;
 return <div className={"appShell"+(compact?" compact":"")}>
  <aside className="sidebar">
   <div className="brand"><span className="brandMark"><Icon name="packs" /></span><span>Modpack<br />Manager</span></div>
   <nav aria-label="Main navigation">
    {([ ["packs", "My packs", "packs"], ["discover","Discover","compass"], ["downloads","Downloads","download"], ["activity", "Activity", "activity"], ["settings", "Settings", "settings"] ] as const).map(([destination, label, icon]) =>
     <button key={destination} className={(page === destination || (destination === "packs" && page === "details")) ? "navItem active" : "navItem"}
      aria-current={(page === destination || (destination === "packs" && page === "details")) ? "page" : undefined} onClick={() => {setPage(destination); if(destination==="packs")clearSearch();}}>
      <Icon name={icon} />{label}{destination==="downloads" && (busy || jobs.length>0) && <span className="notificationDot"/>}{destination === "settings" && appUpdate && <span className="notificationDot" aria-label="App update available" />}
     </button>)}
   </nav>
   <div className="sidebarFooter"><span className="sidebarAvatar">M</span><div><strong>Modpack Manager</strong><small>Version {appVersion}</small></div></div>
  </aside>
  <div className="mainArea">
   <header className="topbar"><span>{title}</span><span className="topbarNote"><span className="statusDot"/> Stable channel</span></header>
   <main className="workspace">
    {libraryWarning && <div className="notice error" role="alert">Changes on disk succeeded but the library could not be saved. Check the affected folders after reopening Manager.</div>}
    {error && <div className="notice error" role="alert"><span>{error}</span><button className="iconButton" aria-label="Dismiss message" onClick={() => setError("")}><Icon name="close" /></button></div>}
    {page==="discover" && <Discover choose={chooseGame} busy={busy}/>}
    {page==="downloads" && <><div className="pageHeading"><div><h1>Downloads</h1><p>Manager processes one installation at a time.</p></div></div>
     {operation && <div className="panel activeOperation"><h2>{operation.title}</h2><code>{operation.root}</code>
      <Progress progress={progress} started={operation.started}/></div>}
     {appInstalling && <div className="panel"><p>{appUpdateStatus}</p></div>}
     {reviewError && <p className="notice error" role="alert">{reviewError}<button className="secondary" disabled={busy} onClick={()=>{setReviewError("");setPage("packs");}}>Back to library</button></p>}
     {batch==="checking" && <div className="panel" role="status">Checking files before updating…<progress/></div>}
     {jobs.length>0 && <div className="panel"><h2>{batch==="review"?"Review updates":"Update queue"}</h2>
      {jobs.map(job=><div className="dataLine" key={job.game+job.root}><div><strong>{games[job.game].pack} · {job.version}</strong><code>{job.root}</code><details><summary>{job.count} changes</summary>{job.notes?.map((note,i)=><p key={i}>{note}</p>)}</details></div>
       {batch==="review" && <button className="textButton" onClick={()=>{setJobs(j=>j.filter(x=>x!==job));if(jobs.length===1)setBatch("idle");}}>Remove</button>}</div>)}
      {batch==="review"?<><p>Close both games before applying changes. Replaced files are backed up.</p>
       <div className="actions"><button className="secondary" onClick={()=>{setBatch("idle");setJobs([]);}}>Cancel</button>
       <button className="primary" onClick={()=>void runQueue()}>Apply updates</button></div></>:
       <button className="secondary" disabled={stopAfter} onClick={()=>{stop.current=true;setStopAfter(true);}}>{stopAfter?"Stopping after current pack…":"Stop after current pack"}</button>}
     </div>}
     {!busy && <div className="emptyState compactEmpty"><Icon name="download"/><h2>Nothing downloading</h2>
      <p>Check My packs for available updates or explore the catalog.</p><button className="secondary" onClick={()=>setPage("discover")}>Browse packs</button></div>}
    </>}
    {batch==="review" && page!=="downloads" && <div className="notice">Updates are ready for review.<button className="secondary" onClick={()=>setPage("downloads")}>View queue</button></div>}
    {page === "packs" && <>
     <div className="pageHeading"><div><h1>My packs</h1><p>Manage your installations and updates.</p></div><button className="primary" disabled={busy} onClick={() => filter==="all"?startWizard():chooseGame(filter)}><Icon name="plus" />Add pack</button></div>
     <Filters game={filter} onGame={setFilter} search={search} onSearch={setSearch}/>
     {updates.length>0 && <div className="updateStrip"><Icon name="download"/><strong>{updates.length} {updates.length===1?"pack has an update":"packs have updates"}</strong>
      <button className="secondary" disabled={busy} onClick={()=>void reviewUpdates()}>Review all updates</button></div>}
     {(!visiblePacks.length && !visibleFarms.length && (!!packs.length || !!farms.length)) && <div className="emptyState compactEmpty">
      <h2>No matching packs</h2><button className="textButton" onClick={clearSearch}>Show all packs</button></div>}
     <div className={"libraryGroups"+(visiblePacks.length===1 && visibleFarms.length===1?" paired":"")}>
     {!packs.length && !farms.length ? <div className="emptyState welcome"><div className="welcomeArt"><Landscape game="minecraft"/><Landscape game="stardew"/></div><h2>Your first pack starts here</h2><p>Choose a game to install a pack or link an existing folder.</p><button className="primary" disabled={busy} onClick={() => filter==="all"?startWizard():chooseGame(filter)}>Add your first pack</button></div>
      : !!visiblePacks.length && <section aria-label="Minecraft"><h2 className="gameHeading">Minecraft <small>{visiblePacks.length}</small></h2><div className="packGrid">{visiblePacks.map((pack) => {
       const next = views[rootKey(pack.root)]; const status = packStatus(pack.root); const current = status === "Up to date";
       const ready = next?.data && !next.error && next.data.plan.items.length > 0 ? next.data : null;
       const checking = loading.includes(rootKey(pack.root));
       return <article className="packCard" key={rootKey(pack.root)}>
        <Cover game="minecraft" tag="Forge · 1.20.1"/>
        <div className="packBody"><div className="packTitleRow"><div><h2>TerraFirmaGreg</h2><p>{packLabel(pack.root)} · NsTut</p></div>
         <details className="packMenu"><summary className="iconButton" aria-label={`Options for ${packLabel(pack.root)}`}><Icon name="more" /></summary><div className="menuPopover"><button onClick={() => void openFolder(pack.root)}><Icon name="folder" />Open folder</button><button disabled={busy} onClick={() => startWizard("existing", pack.root)}>Change folder</button></div></details></div>
         <div className="packVersion">Installed <strong>{pack.version ?? "Not recorded yet"}</strong></div>
         <div className={`packStatus ${current ? "current" : checking ? "loading" : ""}`}><span className="statusDot" />{status}</div>
         <small className="lastChecked">{next?.checkedAt ? "Checked " + dateLabel(next.checkedAt) : ""}</small>
         {ready && <p className="cardUpdateHint">{ready.plan.alreadyApplied ? "Repair" : "Update to"} {ready.patchVersion}. Close Minecraft first.</p>}
         <div className="packActions">{ready
          ? <button className="primary" disabled={busy || checking} onClick={() => void apply(pack.root, ready.patchVersion, ready.plan)}><Icon name="download" />{ready.plan.alreadyApplied ? "Repair pack" : "Update pack"}</button>
          : <button className="secondary" disabled={busy || checking} onClick={() => void refreshPack(pack.root, false)}>Check for updates</button>}
          <button className="textButton" onClick={() => selectPack(pack.root, true)}>Details →</button></div>
        </div>
       </article>;
      })}</div></section>}
     <StardewGroup farms={visibleFarms} stable={stableFarm} disabled={busy} openFolder={openFolder}
       details={farm => { setFarmRoot(farm.root); setTab("overview"); setQuery(""); setPage("details"); }}
       manage={manageFarm}
       remove={farm => {
        try { updateFarms(farms.filter(f => f !== farm)); } catch { setError("Could not update the library."); }
       }} />
     </div>
    </>}
    {page === "details" && detailFarm && <>
     <button className="backButton" onClick={() => setPage("packs")}><Icon name="arrow" />My packs</button>
     {banner}{launchPrompt}
     <div className="pageHeading detailHeading"><div><h1>{games.stardew.pack} <span className="editionBadge">NsTut</span></h1><p>Stardew Valley · {detailFarm.version ?? "Linked folder"}</p></div>
      <button className="primary" disabled={busy} onClick={() => { startWizard("stardew"); setSelectedFarm(detailFarm); }}>{!detailFarm.version ? "Review changes" : stableFarm && stableFarm !== detailFarm.version ? "Review update" : "Check or repair"}</button></div>
     {packTabs}
     <section role="tabpanel" aria-labelledby={`tab-${tab}`} id={`panel-${tab}`}>
      {sharedTabs}
      {tab === "overview" && <div className="panel">
       <h2>Installation location</h2><code>{detailFarm.root}</code>
       <div className="actions"><button className="secondary" onClick={() => void openFolder(detailFarm.root)}>Open folder</button></div>
       {detailFarm.version ? <><h2>Start with SMAPI</h2><code>{detailFarm.launcher}</code></> : <p>Review the missing or outdated files before applying changes.</p>}
      </div>}
      {tab === "mods" && <div className="panel"><div className="sectionHeading"><div><h2>Managed mods</h2><p>Versions recorded at the last check.</p></div>
       <input aria-label="Search mods" placeholder="Search mods…" value={query} onChange={event => setQuery(event.target.value)} /></div>
       <ul className="farmReview">{farmMods.map(mod => <li key={mod.name}><span>{mod.name}</span><span>{mod.version ?? (detailFarm.components ? "Missing" : "Check required")}</span></li>)}</ul>
       {!farmMods.length && <p>No mods match your search.</p>}
       {!detailFarm.components && <p>Check or repair this pack to record all component versions.</p>}</div>}
      {tab === "history" && <div className="panel"><h2>Update history</h2>{historyList(activity.filter(entry => activityGame(entry) === "stardew" && rootKey(entry.root) === rootKey(detailFarm.root)))}</div>}
     </section>
    </>}
    {page === "details" && !detailFarm && selectedPack && <>
     <button className="backButton" onClick={() => setPage("packs")}><Icon name="arrow" />My packs</button>
     {banner}{launchPrompt}
     <div className="pageHeading detailHeading"><div><h1>TerraFirmaGreg <span className="editionBadge">NsTut</span></h1><p>{packLabel(selectedRoot)} · Forge 1.20.1</p></div><span className="statusPill">{packStatus(selectedRoot)}</span></div>
     {packTabs}
     <section id={`panel-${tab}`} role="tabpanel" aria-labelledby={`tab-${tab}`}>
      {sharedTabs}
      {tab === "overview" && <div className="detailStack">
       <div className="panel updatePanel"><div className="sectionHeading"><h2>{view?.verifying ? "Verifying installation…" : tfg?.plan.items.length ? (tfg.plan.alreadyApplied ? "Repair this installation" : "An update is ready") : "Pack updates"}</h2><button className="secondary" disabled={busy || loading.includes(rootKey(selectedRoot))} onClick={() => void refreshPack(selectedRoot, false)}>Check for updates</button></div>
        <div className="versionPair"><div><small>Installed version</small><strong>{selectedPack.version ?? "Not recorded yet"}</strong></div><span>→</span><div><small>Latest version</small><strong>{tfg?.patchVersion ?? (view?.error ? "Check unavailable" : "Checking…")}</strong></div></div>
        {view?.error ? <div className="notice error">{view.error}</div> : view?.verifying ? <p role="status">The update finished. Checking installed files before showing available changes.</p> : tfg && (!tfg.plan.items.length ? <p className="upToDate"><Icon name="check" />Your pack is up to date.</p> : <><p>{tfg.plan.items.length} changes are ready. Close Minecraft before updating.</p><button className="primary" disabled={busy || loading.includes(rootKey(selectedRoot))} onClick={() => void apply(selectedRoot, tfg.patchVersion, tfg.plan)}><Icon name="download" />{tfg.plan.alreadyApplied ? "Repair pack" : "Update pack"}</button></>)}
        {tfg?.plan.warnings.map((warning) => <div className="notice warning" key={warning}>{warning}</div>)}
        {Boolean(tfg?.plan.items.length) && <details className="updateDetails"><summary>View update details</summary><div className="operations">{tfg?.plan.items.map((item, index) => <div key={index}><strong>{item.kind === "migratePack" ? "Upgrade base pack" : item.kind}</strong><code>{item.path}</code><p>{item.detail}</p></div>)}</div></details>}
       </div>
       <div className="panel locationPanel"><div><h2>Installation location</h2><code>{selectedRoot}</code></div><div className="actions"><button className="secondary" onClick={() => void openFolder(selectedRoot)}><Icon name="folder" />Open folder</button><button className="textButton" disabled={busy} onClick={() => startWizard("existing", selectedRoot)}>Change folder</button></div></div>
      </div>}
      {tab === "mods" && <div className="panel"><div className="sectionHeading"><div><h2>Managed mods</h2><p>The custom mods maintained by this fork.</p></div><label className="searchLabel"><span className="srOnly">Search mods</span><input value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Search mods…" /></label></div>
       {!tfg ? <p>Check the pack for updates to load its mods.</p> : <><div className="modList">{filteredMods.map((mod) => <details className="modRow" key={mod.id}><summary><strong>{mod.name}</strong><span>{mod.version}</span><span className="modTarget">{mod.targets.includes("server") ? "Client + server" : "Client only"}</span></summary><div className="modDetails"><span>{mod.source}</span><code>{mod.fileName}</code></div></details>)}</div>{!filteredMods.length && <p>No mods match your search.</p>}</>}
      </div>}
      {tab === "history" && <div className="panel"><h2>Update history</h2>{view?.state && <p className="muted">Last installed: {view.state.manifestVersion} · {dateLabel(view.state.appliedAt)}</p>}{historyList(packHistory)}</div>}
     </section>
    </>}
    {page === "activity" && <><div className="pageHeading"><div><h1>Activity</h1><p>Updates, installations, and recovery details.</p></div><input type="search" aria-label="Search activity" placeholder="Search activity" value={activityQuery} onChange={e=>setActivityQuery(e.target.value)}/></div>{operation && <div className="panel activeOperation"><h2>{operation.title}</h2><p>{games[operation.game].name + " · " + packLabel(operation.root, operation.game)}</p><p>{progress?.message ?? "Preparing…"}</p><progress max={progress?.total || 1} value={progress?.total ? progress.current : undefined} /></div>}<div className="panel">{historyList(activity.filter(e=>[e.title,e.root,e.detail,e.root?games[activityGame(e)].name:"Manager"].join(" ").toLowerCase().includes(activityQuery.trim().toLowerCase())))}</div></>}
    {page === "settings" && <><div className="pageHeading"><div><h1>Settings</h1><p>Appearance and automatic updates.</p></div></div>
     <section className="panel preferences"><div><h2>Library density</h2><p>Adjust card size and spacing on this device.</p></div><div className="segments">{["Comfortable","Compact"].map((label,i)=><button key={label} className={compact===!!i?"chosen":""} aria-pressed={compact===!!i} onClick={()=>{setCompact(!!i);try{localStorage.setItem("manager.density",i?"compact":"comfortable");}catch{setError("Could not save this preference.");}}}>{label}</button>)}</div></section><section className="panel settingsPanel"><div className="sectionHeading"><div><h2>Modpack Manager</h2><p>Installed version {appVersion}</p></div><span className="statusPill">{!appChecked || appChecking ? "Checking…" : appCheckFailed ? "Check unavailable" : appUpdate ? "Update available" : "Up to date"}</span></div>
     <p>App updates are checked every six hours. Manager checks Minecraft and Stardew Valley releases every 30 minutes while Manager is open.</p>
     {appUpdate && <div className="appUpdateAvailable"><strong>Version {appUpdate.version} is available</strong><p>{appUpdate.body || "A new signed update is ready."}</p></div>}
     <div className="actions"><button className="secondary" disabled={appChecking || appInstalling} onClick={() => void checkAppUpdater(false)}>Check for app updates</button>{appUpdate && <button className="primary" disabled={busy || wizardOpen || appChecking} onClick={() => void installAppUpdate()}>Update app and restart</button>}</div>
     {appUpdateStatus && <p role="status">{appUpdateStatus}</p>}
    </section></>}
   </main>
  </div>
  {toast && <div className="feedback" role="status">{toast}</div>}
  {appUpdate && showUpdateToast && <aside className="updateToast" role="status"><div><strong>App update available</strong><span>Modpack Manager {appUpdate.version}</span></div><button className="textButton" onClick={() => { setPage("settings"); setShowUpdateToast(false); }}>View</button><button className="iconButton" aria-label="Dismiss update notification" onClick={() => setShowUpdateToast(false)}><Icon name="close" /></button></aside>}
  {(operation || appInstalling) && <div className="transferBar" role="status"><span className="transferIcon"><Icon name="download" /></span><div><strong>{operation?.title ?? "Updating Modpack Manager"}</strong><span>{appInstalling ? appUpdateStatus : progress?.message ?? "Preparing…"}</span></div>{operation && <progress max={progress?.total || 1} value={progress?.total ? progress.current : undefined} />}<button className="textButton" onClick={() => setPage(appInstalling ? "settings" : "downloads")}>View {appInstalling ? "update" : "downloads"} →</button></div>}
  <dialog ref={dialog} className="addDialog" aria-labelledby="wizard-title" onCancel={(event) => { if (validating) event.preventDefault(); else setWizardOpen(false); }}>
   <div className="dialogHeading"><div><small>{selectedFarm || replaceRoot ? "MANAGE PACK" : "ADD PACK"}{step !== "choose" && step !== "actions" && " · " + games[game].name}</small>
    <h2 id="wizard-title" tabIndex={-1}>{step === "choose" ? "Choose a game" : step === "actions" ? games[game].name :
     step === "stardew" ? (selectedFarm ? "Check or repair pack" : "Install new pack") :
     step === "linkFarm" ? "Use existing installation" : step === "existing" ? (replaceRoot ? "Change installation folder" : "Use existing installation") :
     step === "location" ? "Where should TerraFirmaGreg live?" : step === "review" ? "Ready to install" : step === "installing" ? "Installing your pack" : "Your pack is ready"}</h2></div><button className="iconButton" disabled={validating} aria-label={selectedFarm || replaceRoot ? "Close Manage pack" : "Close Add pack"} onClick={() => setWizardOpen(false)}><Icon name="close" /></button></div>
   {!selectedFarm && !replaceRoot && <div className="stepTrack" aria-label={"Step "+wizardStage+" of 5"}>{["Game","Pack","Location","Review","Ready"].map((name,i)=><span key={name} aria-current={i+1===wizardStage?"step":undefined} className={i<wizardStage?"lit":""}>{name}</span>)}</div>}
   {wizardError && <div className="notice error" role="alert">{wizardError}</div>}
   {step === "choose" && <div className="wizardChoices gameChoices">
    {gameIds.map(id => <button key={id} className={id} onClick={() => { setGame(id); setStep("actions"); }}>
     <Landscape game={id}/><strong>{games[id].name}</strong><span>{games[id].pack}</span>
    </button>)}
   </div>}
   {step === "actions" && <>
    <div className="chosenPack"><Icon name={games[game].icon}/><strong>{games[game].pack}</strong><small>NsTut edition</small></div>
    <div className="wizardChoices">
     <button autoFocus onClick={() => {setFarmStage(3);setStep(games[game].installStep);}}><span className="choiceIcon"><Icon name="download" /></span><strong>Install new pack</strong><span>{games[game].install}</span></button>
     <button onClick={() => {setFarmStage(3);setStep(games[game].existingStep);}}><span className="choiceIcon"><Icon name="folder" /></span><strong>Use existing installation</strong><span>{games[game].existing}</span></button>
    </div>
    <div className="dialogActions"><button className="textButton" onClick={() => setStep("choose")}>Back</button></div>
   </>}
   {wizardOpen && (step === "stardew" || step === "linkFarm") && <StardewWizard stage={setFarmStage} initial={selectedFarm} linking={step === "linkFarm"} busy={busy} setValidating={setValidating}
     begin={(root,title) => beginOperation(root,title,"stardew")} end={finishOperation}
     failed={(root,message) => log(root,games.stardew.pack,"error",message,null,"stardew")}
     save={(farm,detail,backup) => {
       if (step !== "linkFarm") log(farm.root,games.stardew.pack,"success",detail,backup,"stardew");
       updateFarms([farm, ...farms.filter(f => f !== selectedFarm && rootKey(f.root) !== rootKey(farm.root))]);
       if (step === "linkFarm") log(farm.root,games.stardew.pack,"success",detail,backup,"stardew");
       if (page === "details" && selectedFarm) setFarmRoot(farm.root);
     }}
     back={() => selectedFarm ? setWizardOpen(false) : setStep("actions")}
     close={() => {setWizardOpen(false); clearSearch(); setPage("packs");}} />}
   {(step === "existing" || step === "location") && <><p>{step === "existing" ? "Choose the game folder containing mods and config inside your TFG instance." : "Choose a parent folder. We’ll create a new TerraFirmaGreg-NsTut folder inside it with the complete pack and a Prism Launcher import ZIP."}</p>{wizardOpen && !replaceRoot && <Locations disabled={validating} existing={step==="existing"} choose={root=>{setFolder(root);setWizardError("");}}/>}<label>{step === "existing" ? "Game folder" : "Parent folder"}<div className="pathRow"><input autoFocus aria-label={step === "existing" ? "Game folder" : "Parent folder"} value={folder} disabled={validating} spellCheck={false} placeholder={step === "existing" ? "Your instance’s .minecraft or minecraft folder" : "Folder that will contain the new pack"} onChange={(event) => { setFolder(event.target.value); setWizardError(""); }} /><button className="secondary" disabled={validating} onClick={() => void browseFolder()}>Browse</button></div></label><div className="dialogActions"><button className="textButton" disabled={validating} onClick={() => { if (replaceRoot) setWizardOpen(false); else setStep("actions"); setWizardError(""); setReplaceRoot(undefined); setFolder(""); }}>Back</button><button className="primary" disabled={validating || busy || !folder.trim()} onClick={() => void validateFolder()}>{validating ? "Checking folder…" : step === "existing" ? "Add installation" : "Continue"}</button></div></>}
   {step === "review" && installPlan && <><div className="installSummary"><span className="choiceIcon"><Icon name="packs" /></span><div><strong>TerraFirmaGreg · NsTut</strong><p>{installPlan.version} · Minecraft {installPlan.minecraftVersion}</p></div></div><dl><dt>Install location</dt><dd><code>{installPlan.destination}</code></dd><dt>Download</dt><dd>{installPlan.artifactCount} artifacts{installPlan.freeBytes != null && " · "+bytes(installPlan.freeBytes)+" free"}</dd><dt>Play with</dt><dd>Prism Launcher · Forge {installPlan.forgeVersion}</dd></dl><p>All pack files will be downloaded and verified. Allow space for the pack and its import ZIP.</p><div className="dialogActions"><button className="textButton" disabled={busy} onClick={() => setStep("location")}>Back</button><button className="primary" disabled={busy} onClick={() => void freshInstall()}>Install pack</button></div></>}
   {step === "installing" && operation && <><Progress progress={progress} started={operation.started}/><p className="muted">You can keep using the Manager while this runs.</p><button className="secondary" onClick={() => setWizardOpen(false)}>Continue in background</button></>}
   {step === "finish" && installed && <><p>Import your pack in Prism Launcher: <strong>Add Instance → Import</strong>, then select:</p><code className="archivePath">{installed.archivePath}</code><p>After importing, connect the playable instance’s game folder here for future updates. You can also launch the prepared instance directly if you installed it in Prism’s instances folder.</p><div className="dialogActions"><button className="secondary" onClick={() => void openFolder(installed.instancePath)}>Open install folder</button><button className="primary" onClick={() => { setWizardOpen(false); selectPack(installed.minecraftRoot, true); }}>View pack</button></div></>}
  </dialog>
 </div>;
}
