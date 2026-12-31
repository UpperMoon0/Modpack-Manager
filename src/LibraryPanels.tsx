import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { gameIds, games, type Game } from "./games";
import { Landscape } from "./Landscape";
import { Icon } from "./Icon";
import type { ActivityEntry } from "./library";
import type { PatchProgress, PatchPlan } from "./types";

export const descriptions = {
 minecraft: "Build an industrial world from stone tools to automated factories in TerraFirmaGreg.",
 stardew: "Refresh your farm with illustrated portraits, Penny’s sprites and Simple Logistics.",
};
export function bytes(n:number) {
 const unit=n>=2**30?3:n>=2**20?2:n>=1024?1:0;
 return (n/1024**unit).toFixed(unit?1:0)+" "+["B","KB","MB","GB"][unit];
}
export function Cover({game,tag}:{game:Game;tag:string}) {
 return <div className="packCover"><Landscape game={game}/><span className="coverTag"><Icon name={games[game].icon}/>{tag}</span></div>;
}
export function AvailablePack({game,busy,choose}:{game:Game;busy:boolean;choose:(game:Game)=>void}) {
 const {name,pack}=games[game];
 return <section aria-label={name}>
  <h2 className="gameHeading">{name}</h2>
  <div className="packGrid"><article className="packCard availablePack">
   <Cover game={game} tag={game==="minecraft"?"Forge · 1.20.1":"SMAPI"}/>
   <div className="packBody">
    <h2>{pack}</h2><p>{descriptions[game]}</p>
    <div className="packActions"><span>Available to install</span>
     <button className="secondary" aria-label={"Add to library · "+pack} disabled={busy} onClick={()=>choose(game)}><Icon name="plus"/>Add to library</button>
    </div>
   </div>
  </article></div>
 </section>;
}
export function Filters({game,onGame,search,onSearch}:{game:Game|"all";onGame:(g:Game|"all")=>void;search:string;onSearch:(s:string)=>void}){
 return <div className="filters"><div className="segments" role="radiogroup" aria-label="Game">
  {(["all",...gameIds] as const).map(id=><label key={id} className={game===id?"chosen":""}>
   <input type="radio" className="srOnly" name="game" checked={game===id} onChange={()=>onGame(id)}/>
   {id==="all"?"All games":games[id].name}</label>)}</div>
  <label className="quickSearch"><Icon name="search"/><input aria-label="Search packs" type="search" placeholder="Search packs" value={search} onChange={e=>onSearch(e.target.value)}/></label>
 </div>;
}
export interface Job {game:Game;root:string;version:string;reviewed?:PatchPlan;fingerprint?:string;count:number;notes?:string[];removals?:string[]}
export function Progress({progress,started}:{progress:PatchProgress|null;started:number}){
 const [now,setNow]=useState(Date.now);
 useEffect(()=>{const timer=setInterval(()=>setNow(Date.now()),1000);return ()=>clearInterval(timer);},[]);
 const seconds=Math.max(1,(now-started)/1000);
 const rate=progress && progress.phase==="downloading" && seconds>2 ? progress.current/seconds : 0;
 return <><progress max={progress?.total||1} value={progress?.total?progress.current:undefined}/>
 <p><span>{progress?.message || "Preparing files…"}</span>{progress && progress.total>0 ? " · "+progress.current+" / "+progress.total : ""}
 {progress && rate>0 && progress.total>progress.current ? " · "+rate.toFixed(2)+" files/s · about "+Math.ceil((progress.total-progress.current)/rate)+"s left":""}</p></>;
}
export function Locations({existing,choose,disabled}:{existing:boolean;disabled:boolean;choose:(root:string)=>void}){
 const [paths,setPaths]=useState<string[]>([]);
 useEffect(()=>{
  let active=true;
  void invoke<{parent:string|null;instances:string[]}>("minecraft_locations").then(data=>{
   if(!active || !data)return;
   if(existing) setPaths(data.instances);
   else if(data.parent)setPaths([data.parent]);
  }).catch(()=>{});
  return ()=>{active=false;};
 },[existing]);
 return paths.length?<div className="locations"><small>{existing?"Detected instances":"Recommended Prism folder"}</small>
 {paths.map(path=><button key={path} disabled={disabled} className="textButton" onClick={()=>choose(path)}>{path}</button>)}</div>:null;
}
interface Snapshot {id:string;created:string;bytes:number}
interface BackupProps {
 game: Game; root: string; entries: ActivityEntry[]; busy:boolean;
 open:(root:string)=>void;
 change:(id:string|null)=>Promise<void>;
}
export function Backups({game,root,entries,busy,open,change}:BackupProps){
 const [list,setList]=useState<Snapshot[]>([]);
 const [error,setError]=useState("");
 const [restore,setRestore]=useState<Snapshot>();
 const [tick,refresh]=useState(0);
 useEffect(()=>{
  let active=true;
  void invoke<Snapshot[]>("list_snapshots",{game,root}).then(items=>{
   if(active && Array.isArray(items)){setList(items);setError("");}
  }).catch(err=>{if(active)setError(String(err));});
  return ()=>{active=false;};
 },[root,game,tick]);
 async function run(id:string|null) {
  setRestore(undefined);setError("");
  try {await change(id);refresh(t=>t+1);} catch(err){setError(String(err));}
 }
 return <div className="detailStack"><section className="panel">
  <div className="sectionHeading"><h2>Restore points</h2><button className="secondary" disabled={busy} onClick={()=>void run(null)}>Create snapshot</button></div>
  <p>Close the game first. Snapshots include {game==="minecraft"?"mods and config":"the Mods folder"}, including your own mods. Saves and launchers stay untouched.</p>
  {error && <p className="notice error" role="alert">{error}</p>}
  {restore && <div className="confirmBox"><strong>Replace the current folders with the snapshot from {new Date(restore.created).toLocaleString()}?</strong>
   <p>Files added since then will be removed from the active folders. Manager saves a safety snapshot first.</p>
   <div className="actions"><button className="secondary" onClick={()=>setRestore(undefined)}>Cancel</button><button disabled={busy} className="primary" onClick={()=>void run(restore.id)}>Confirm restore</button></div></div>}
  {!list.length && !error && <p>No snapshots yet.</p>}
  {list.map(s=><div key={s.id} className="dataLine"><span>{new Date(s.created).toLocaleString()} · {bytes(s.bytes)}</span>
   <button className="textButton" disabled={busy} onClick={()=>setRestore(s)}>Restore</button></div>)}
 </section><section className="panel"><h2>Update backups</h2><p>These contain individual files replaced by an update. Open the folder for manual recovery.</p>
 {entries.filter(e=>e.backupPath && !e.title.includes("snapshot")).map(e=><div className="dataLine" key={e.id}><span>{new Date(e.at).toLocaleString()}</span>
  <button className="textButton" onClick={()=>open(e.backupPath!)}>Open backup</button></div>)}</section></div>;
}
