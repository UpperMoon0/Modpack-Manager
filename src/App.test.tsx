// @vitest-environment jsdom
import { act, cleanup, configure, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import { PACKS_KEY, ACTIVITY_KEY } from "./library";
import { ROOT_KEY } from "./channel";
import type { PatchProgress, TfgPlanResponse } from "./types";
// Accessible role queries in jsdom can take seconds on a shared single-core
// worker. Bound each async lookup and each navigation scenario separately.
vi.setConfig({ testTimeout: 30_000 });
configure({ asyncUtilTimeout: 5_000 });

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), plan: vi.fn(), state: vi.fn(), apply: vi.fn(), installPlan: vi.fn(), install: vi.fn(), openFolder: vi.fn(), check: vi.fn(), open: vi.fn(), progress: null as null | ((event: { payload: PatchProgress }) => void) }));
vi.mock("@tauri-apps/api/core", () => ({invoke:mocks.invoke}));
vi.mock("./api", () => ({tfgApi: mocks}));
vi.mock("@tauri-apps/api/app", () => ({getVersion: async () => "1.0.9"}));
vi.mock("@tauri-apps/api/event", () => ({listen: async (_: string, callback: typeof mocks.progress) => {mocks.progress = callback; return () => {};}}));
vi.mock("@tauri-apps/plugin-dialog", () => ({open: mocks.open}));
vi.mock("@tauri-apps/plugin-process", () => ({relaunch: vi.fn()}));
vi.mock("@tauri-apps/plugin-updater", () => ({check: mocks.check}));
function plan(root = "/packs/one/.minecraft", version = "0.13.12-nstut.1", changes = 0): TfgPlanResponse {
 return {patchVersion: version, mods: [{id:"speakers",name:"Simply Speakers",version:"0.9.1",fileName:"speakers.jar",source:"GitHub",targets:["client","server"],url:"https://example.test/mod.jar",sha256:"a".repeat(64)}],plan:{manifestId:"tfg",manifestName:"TFG",manifestVersion:version,target:"client",root,alreadyApplied:false,items:changes ? [{kind:"install",path:"mods/test.jar",detail:"Verified mod"}] : [],warnings:[]}};
}
function state(version = "0.13.12-nstut.1") {return {manifestId:"tfg",manifestVersion:version,target:"client",manifestSource:"tfg://",appliedAt:"2026-10-14T13:00:00Z"};}
function deferred<T>() {let resolve!: (value:T)=>void;const promise=new Promise<T>(r=>{resolve=r;});return {promise,resolve};}
beforeEach(() => {
 vi.clearAllMocks(); mocks.invoke.mockReset().mockResolvedValue(null); mocks.open.mockReset(); mocks.check.mockReset(); localStorage.clear(); mocks.progress=null;
 mocks.plan.mockImplementation(async root => plan(root)); mocks.state.mockResolvedValue(state()); mocks.check.mockResolvedValue(null);
 Object.defineProperty(HTMLDialogElement.prototype,"showModal",{configurable:true,value:function(){this.setAttribute("open","");}});
 Object.defineProperty(HTMLDialogElement.prototype,"close",{configurable:true,value:function(){this.removeAttribute("open");}});
});
afterEach(cleanup);
describe("Manager navigation", () => {
 it("starts Add pack with two games and scopes each action and Back button", () => {
  render(<App />);
  fireEvent.click(screen.getByRole("button",{name:"Add pack"}));
  const dialog=within(screen.getByRole("dialog"));
  expect(dialog.getByRole("heading",{name:"Choose a game"})).toBeTruthy();
  expect(dialog.queryByText("Install new pack")).toBeNull();
  fireEvent.click(dialog.getByRole("button",{name:/Minecraft/}));
  fireEvent.click(dialog.getByRole("button",{name:/Use existing installation/}));
  fireEvent.change(dialog.getByRole("textbox"),{target:{value:"/minecraft"}});
  fireEvent.click(dialog.getByText("Back"));
  expect(dialog.getByRole("heading",{name:"Minecraft"})).toBeTruthy();
  fireEvent.click(dialog.getByText("Back"));
  fireEvent.click(dialog.getByRole("button",{name:/Stardew Valley/}));
  expect(screen.getByRole("dialog").textContent).not.toMatch(/Minecraft|TFG|Prism|Forge/);
  expect(dialog.getByText("Install new pack")).toBeTruthy();
  expect(dialog.getByText("Use existing installation")).toBeTruthy();
  expect(mocks.invoke.mock.calls.map(([cmd])=>cmd)).toEqual(["minecraft_locations"]);
  expect(mocks.installPlan).not.toHaveBeenCalled();
 });
 it.each(["current", "repair", "new release"] as const)("discards the completed update plan while verifying, then shows %s", async (outcome) => {
  const root="/packs/one/.minecraft",other="/packs/two/.minecraft",version="0.13.17-nstut.2";
  const verification=deferred<TfgPlanResponse>();
  localStorage.setItem(ROOT_KEY,root);localStorage.setItem(PACKS_KEY,JSON.stringify([{root},{root:other}]));
  mocks.plan.mockImplementation(async folder=>plan(folder,version,1));
  mocks.apply.mockResolvedValue({state:state(version),backupPath:"/backup/one",changedPaths:27});
  render(<App />);await screen.findAllByRole("button",{name:"Update pack"});
  fireEvent.click(within(screen.getAllByRole("article")[0]).getByRole("button",{name:"Details →"}));
  mocks.plan.mockImplementation(folder=>folder===root?verification.promise:Promise.resolve(plan(folder,version,1)));
  fireEvent.click(screen.getByRole("button",{name:"Update pack"}));
  await screen.findByRole("heading",{name:"Verifying installation…"});
  expect(screen.queryByText("An update is ready")).toBeNull();
  expect(screen.queryByText(/changes are ready/)).toBeNull();
  expect(screen.queryByText("mods/test.jar")).toBeNull();
  expect(screen.queryByText("Your pack is up to date.")).toBeNull();
  expect(screen.queryByRole("button",{name:"Update pack"})).toBeNull();
  expect(screen.queryByRole("button",{name:"Repair pack"})).toBeNull();
  expect((screen.getByRole("button",{name:"Check for updates"}) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getAllByRole("button",{name:"Library"})[0]);
  const cards=screen.getAllByRole("article");
  expect(within(cards[0]).getByText("Verifying installation…")).toBeTruthy();
  expect(within(cards[0]).queryByRole("button",{name:"Update pack"})).toBeNull();
  expect(within(cards[1]).getByRole("button",{name:"Update pack"})).toBeTruthy();
  expect(mocks.apply).toHaveBeenCalledTimes(1);
  fireEvent.click(within(cards[0]).getByRole("button",{name:"Details →"}));
  const checked=plan(root,outcome==="new release"?"0.13.17-nstut.3":version,outcome==="current"?0:1);
  checked.plan.alreadyApplied=outcome!=="new release";
  mocks.state.mockResolvedValue(state(version));
  await act(async()=>verification.resolve(checked));
  if(outcome==="current") expect(screen.getByText("Your pack is up to date.")).toBeTruthy();
  else expect(screen.getByRole("button",{name:outcome==="repair"?"Repair pack":"Update pack"})).toBeTruthy();
  expect(screen.queryByRole("heading",{name:"Verifying installation…"})).toBeNull();
 });
 it("keeps the successful installed state without reviving old changes if verification fails", async () => {
  const root="/packs/one/.minecraft",version="0.13.17-nstut.2";
  localStorage.setItem(ROOT_KEY,root);
  mocks.plan.mockResolvedValueOnce(plan(root,version,1)).mockRejectedValueOnce(new Error("Verification unavailable"));
  mocks.apply.mockResolvedValue({state:state(version),backupPath:"/backup/one",changedPaths:27});
  render(<App />);await screen.findByRole("button",{name:"Update pack"});
  fireEvent.click(screen.getByRole("button",{name:"Details →"}));
  fireEvent.click(screen.getByRole("button",{name:"Update pack"}));
  await screen.findByText("Verification unavailable");
  expect(screen.queryByRole("button",{name:"Update pack"})).toBeNull();
  expect(screen.queryByText("mods/test.jar")).toBeNull();
  expect(screen.queryByText("Your pack is up to date.")).toBeNull();
  expect(screen.queryByText("Verifying installation…")).toBeNull();
  expect(JSON.parse(localStorage.getItem(PACKS_KEY)!)[0].version).toBe(version);
  fireEvent.click(screen.getByRole("tab",{name:"Update history"}));
  expect(screen.getByText(new RegExp(`Last installed: ${version}`))).toBeTruthy();
  expect(screen.getByText(`Updated to ${version}`)).toBeTruthy();
  fireEvent.click(screen.getByRole("tab",{name:"Overview"}));
  const retry=screen.getByRole("button",{name:"Check for updates"}) as HTMLButtonElement;
  expect(retry.disabled).toBe(false);
  mocks.plan.mockResolvedValue(plan(root,version));mocks.state.mockResolvedValue(state(version));
  fireEvent.click(retry);await screen.findByText("Your pack is up to date.");
 });
 it("disables the details update action while its plan is being refreshed", async () => {
  const root="/packs/one/.minecraft",pending=deferred<TfgPlanResponse>();
  localStorage.setItem(ROOT_KEY,root);
  mocks.plan.mockResolvedValueOnce(plan(root,"0.13.17-nstut.2",1)).mockReturnValueOnce(pending.promise);
  render(<App />);await screen.findByRole("button",{name:"Update pack"});
  fireEvent.click(screen.getByRole("button",{name:"Details →"}));
  fireEvent.click(screen.getByRole("button",{name:"Check for updates"}));
  const button=screen.getByRole("button",{name:"Update pack"}) as HTMLButtonElement;
  expect(button.disabled).toBe(true);fireEvent.click(button);expect(mocks.apply).not.toHaveBeenCalled();
  await act(async()=>pending.resolve(plan(root)));
  expect(screen.queryByRole("button",{name:"Update pack"})).toBeNull();
  expect(screen.getByText("Your pack is up to date.")).toBeTruthy();
 });
 it("updates the clicked card directly, locks other actions and refreshes that installation", async () => {
  const one="/packs/one/.minecraft",two="/packs/two/.minecraft",version="0.13.15-nstut.4";
  const pending=deferred<{state:ReturnType<typeof state>;backupPath:string;changedPaths:number}>();
  localStorage.setItem(ROOT_KEY,one);localStorage.setItem(PACKS_KEY,JSON.stringify([{root:one},{root:two}]));
  mocks.plan.mockImplementation(async root=>plan(root,version,1));mocks.apply.mockReturnValue(pending.promise);
  render(<App />);await screen.findAllByRole("button",{name:"Update pack"});
  const cards=screen.getAllByRole("article"),button=within(cards[1]).getByRole("button",{name:"Update pack"});
  expect(within(cards[1]).getByText(`Update to ${version}. Close Minecraft first.`)).toBeTruthy();
  fireEvent.click(button);fireEvent.click(button);
  expect(mocks.apply).toHaveBeenCalledTimes(1);expect(mocks.apply).toHaveBeenCalledWith(two,version,expect.objectContaining({items:expect.any(Array)}));
  expect((within(cards[0]).getByRole("button",{name:"Update pack"}) as HTMLButtonElement).disabled).toBe(true);
  await act(async()=>mocks.progress?.({payload:{phase:"downloading",message:"Downloading mods",current:1,total:3}}));
  expect(screen.getByText("Downloading mods")).toBeTruthy();
  expect(screen.getByRole("heading",{name:"Library"})).toBeTruthy();
  mocks.plan.mockImplementation(async root=>plan(root,version,root===two?0:1));
  mocks.state.mockResolvedValue(state(version));
  await act(async()=>pending.resolve({state:state(version),backupPath:"/backup/two",changedPaths:3}));
  await waitFor(()=>expect(within(screen.getAllByRole("article")[1]).getByText("Up to date")).toBeTruthy());
  expect(within(screen.getAllByRole("article")[1]).getByRole("button",{name:"Check for updates"})).toBeTruthy();
  expect(JSON.parse(localStorage.getItem(ACTIVITY_KEY)!)[0].root).toBe(two);
 });
 it("offers repair on the card for drift in an already installed version", async () => {
  const root="/packs/one/.minecraft",version="0.13.15-nstut.4";
  localStorage.setItem(ROOT_KEY,root);
  mocks.plan.mockImplementation(async()=>{const result=plan(root,version,1);result.plan.alreadyApplied=true;return result;});
  mocks.apply.mockReturnValue(deferred().promise);
  render(<App />);fireEvent.click(await screen.findByRole("button",{name:"Repair pack"}));
  expect(mocks.apply).toHaveBeenCalledWith(root,version,expect.objectContaining({items:expect.any(Array)}));
 });
 it("disables the card update while its checked plan is being refreshed", async () => {
  vi.useFakeTimers();
  try {
   const pending=deferred<TfgPlanResponse>();localStorage.setItem(ROOT_KEY,"/packs/one/.minecraft");
   mocks.plan.mockResolvedValueOnce(plan(undefined,"0.13.15-nstut.4",1)).mockReturnValueOnce(pending.promise);
   render(<App />);await act(async()=>{await Promise.resolve();});
   await act(async()=>{await vi.advanceTimersByTimeAsync(30*60*1000);});
   const button=screen.getByRole("button",{name:"Update pack"}) as HTMLButtonElement;
   expect(button.disabled).toBe(true);fireEvent.click(button);expect(mocks.apply).not.toHaveBeenCalled();
   await act(async()=>pending.resolve(plan()));
   expect(screen.queryByRole("button",{name:"Update pack"})).toBeNull();
   expect(screen.getByRole("button",{name:"Check for updates"})).toBeTruthy();
  } finally {vi.useRealTimers();}
 });
 it("migrates the old folder, hides setup on the main page and separates searchable mods and settings", async () => {
  localStorage.setItem(ROOT_KEY,"/packs/one/.minecraft"); render(<App />);
  await screen.findByText("Up to date");
  expect(screen.queryByLabelText("Parent folder")).toBeNull();expect(screen.queryByText("Simply Speakers")).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"Details →"}));
  fireEvent.click(screen.getByRole("tab",{name:"Mods"}));await screen.findByText("Simply Speakers");
  fireEvent.change(screen.getByRole("textbox",{name:"Search mods"}),{target:{value:"not-a-mod"}});expect(screen.queryByText("Simply Speakers")).toBeNull();expect(screen.getByText("No mods match your search.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Settings"}));await screen.findByRole("heading",{name:"Modpack Manager"});
  expect(screen.queryByRole("heading",{name:"TerraFirmaGreg"})).toBeNull();
  expect(JSON.parse(localStorage.getItem(PACKS_KEY)!)[0].root).toBe("/packs/one/.minecraft");
 });
 it("keeps the transfer visible across pages and stores completion history for its actual installation", async () => {
  const pending=deferred<{state:ReturnType<typeof state>;backupPath:string;changedPaths:number}>();
  localStorage.setItem(ROOT_KEY,"/packs/one/.minecraft");mocks.plan.mockImplementation(async root=>plan(root,"0.13.12-nstut.2",1));mocks.apply.mockReturnValue(pending.promise);
  render(<App />);await screen.findByText("Update available");fireEvent.click(screen.getByRole("button",{name:"Details →"}));fireEvent.click(screen.getByRole("button",{name:"Update pack"}));
  expect(mocks.apply).toHaveBeenCalledWith("/packs/one/.minecraft","0.13.12-nstut.2",expect.objectContaining({items:expect.any(Array)}));
  await act(async()=>mocks.progress?.({payload:{phase:"downloading",message:"Downloading mods",current:3,total:10}}));
  fireEvent.click(screen.getByRole("button",{name:"Settings"}));expect(screen.getByText("Downloading mods")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Activity"}));expect(screen.getAllByText("Downloading mods").length).toBe(1);
  mocks.plan.mockImplementation(async root=>plan(root,"0.13.12-nstut.2"));
  await act(async()=>pending.resolve({state:state("0.13.12-nstut.2"),backupPath:"/backup/one",changedPaths:3}));
  await screen.findByText("Updated to 0.13.12-nstut.2");
  const entries=JSON.parse(localStorage.getItem(ACTIVITY_KEY)!);expect(entries[0].root).toBe("/packs/one/.minecraft");expect(entries[0].backupPath).toBe("/backup/one");
  cleanup();render(<App />);fireEvent.click(screen.getByRole("button",{name:"Activity"}));expect(screen.getByText("Updated to 0.13.12-nstut.2")).toBeTruthy();
 });
 it("keeps late checks scoped to their pack and does not reorder the library", async () => {
  const first=deferred<TfgPlanResponse>();const one="/packs/one/.minecraft",two="/packs/two/.minecraft";
  localStorage.setItem(PACKS_KEY,JSON.stringify([{root:one},{root:two}]));mocks.plan.mockImplementation(root=>root===one?first.promise:Promise.resolve(plan(root,"0.13.12-nstut.3",1)));
  render(<App />);await screen.findByText("Update available");fireEvent.click(within(screen.getAllByRole("article")[1]).getByRole("button",{name:"Details →"}));
  await act(async()=>first.resolve(plan(one,"0.13.12-nstut.1")));
  expect(screen.getByText("0.13.12-nstut.3")).toBeTruthy();fireEvent.click(screen.getByRole("button",{name:"Update pack"}));
  await waitFor(()=>expect(mocks.apply).toHaveBeenCalledWith(two,"0.13.12-nstut.3",expect.objectContaining({items:expect.any(Array)})));
  expect(JSON.parse(localStorage.getItem(PACKS_KEY)!).map((p:{root:string})=>p.root)).toEqual([one,two]);
 });
 it("ignores an older response when a newer check already finished", async()=>{
  vi.useFakeTimers();
  try {
   const old=deferred<TfgPlanResponse>();localStorage.setItem(ROOT_KEY,"/packs/one/.minecraft");mocks.plan.mockReturnValueOnce(old.promise).mockResolvedValue(plan(undefined,"0.13.12-nstut.4",1));
   render(<App />);
   await act(async()=>{await vi.advanceTimersByTimeAsync(30*60*1000);});
   fireEvent.click(screen.getByRole("button",{name:"Details →"}));
   expect(mocks.plan).toHaveBeenCalledTimes(2);
   await act(async()=>old.resolve(plan()));
   expect(screen.getByText("0.13.12-nstut.4")).toBeTruthy();
  } finally {vi.useRealTimers();}
 });
 it("does not restore a replaced folder when its older check completes", async () => {
  const old = deferred<TfgPlanResponse>();
  const previous = "/packs/old/.minecraft", replacement = "/packs/new/.minecraft";
  localStorage.setItem(ROOT_KEY, previous);
  mocks.plan.mockImplementation(root => root === previous ? old.promise : Promise.resolve(plan(root)));
  render(<App />);
  fireEvent.click(screen.getByText("Change folder"));
  fireEvent.change(screen.getByRole("textbox", { name: "Game folder" }), { target: { value: replacement } });
  fireEvent.click(screen.getByRole("button", { name: "Add installation" }));
  await waitFor(() => expect(localStorage.getItem(ROOT_KEY)).toBe(replacement));
  await act(async () => old.resolve(plan(previous)));
  expect(JSON.parse(localStorage.getItem(PACKS_KEY)!).map((pack: { root: string }) => pack.root)).toEqual([replacement]);
  fireEvent.click(screen.getAllByRole("button", { name: "Library" })[0]);
  expect(within(screen.getByRole("region",{name:"Minecraft"})).getAllByRole("article")).toHaveLength(1);
 });
 it("validates a new install in a wizard and passes the reviewed version to installation",async()=>{
  mocks.installPlan.mockResolvedValue({version:"0.13.12-nstut.1",destination:"/new/TerraFirmaGreg-NsTut-2",artifactCount:304,minecraftVersion:"1.20.1",forgeVersion:"47.4.13"});mocks.install.mockResolvedValue({version:"0.13.12-nstut.1",minecraftRoot:"/new/TerraFirmaGreg-NsTut-2/.minecraft",instancePath:"/new/TerraFirmaGreg-NsTut-2",archivePath:"/new/TerraFirmaGreg-NsTut-2/TFG.zip"});
  render(<App />);fireEvent.click(screen.getByRole("button",{name:"Add pack"}));fireEvent.click(screen.getByRole("button",{name:/Minecraft/}));fireEvent.click(screen.getByRole("button",{name:/Install new/}));
  fireEvent.change(screen.getByRole("textbox",{name:"Parent folder"}),{target:{value:"/new"}});fireEvent.click(screen.getByRole("button",{name:"Continue"}));await screen.findByText("Ready to install");
  expect(mocks.installPlan).toHaveBeenCalledWith("/new");expect(screen.getByText("/new/TerraFirmaGreg-NsTut-2")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Install pack"}));await screen.findByText("Your pack is ready");expect(mocks.install).toHaveBeenCalledWith("/new/TerraFirmaGreg-NsTut-2","0.13.12-nstut.1");expect(screen.getByText("/new/TerraFirmaGreg-NsTut-2/TFG.zip")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"View pack"}));expect(localStorage.getItem(ROOT_KEY)).toBe("/new/TerraFirmaGreg-NsTut-2/.minecraft");
 });
 it("does not register an invalid existing folder",async()=>{
  mocks.plan.mockRejectedValue(new Error("Not a compatible pack"));render(<App />);fireEvent.click(screen.getByRole("button",{name:"Add pack"}));fireEvent.click(screen.getByRole("button",{name:/Minecraft/}));fireEvent.click(screen.getByRole("button",{name:/Use existing installation/}));
  fireEvent.change(screen.getByRole("textbox",{name:"Game folder"}),{target:{value:"/wrong"}});fireEvent.click(screen.getByRole("button",{name:"Add installation"}));await screen.findByText("Not a compatible pack");expect(JSON.parse(localStorage.getItem(PACKS_KEY)!)).toEqual([]);expect(localStorage.getItem(ROOT_KEY)).toBeNull();
 });
});

it("shows a finished failure state when checking the pack fails", async () => {
 const root="/packs/one/.minecraft";
 localStorage.setItem(ROOT_KEY,root);localStorage.setItem(PACKS_KEY,JSON.stringify([{root}]));
 mocks.plan.mockRejectedValue(new Error("base marker exists but target core artifact does not match"));
 render(<App />);
 await screen.findByText("Check unavailable");
 fireEvent.click(screen.getByRole("button",{name:"Details →"}));
 await screen.findByText("Check unavailable", {selector:"strong"});
 expect(screen.queryByText("Checking…")).toBeNull();
 expect((screen.getByRole("button",{name:"Check for updates"}) as HTMLButtonElement).disabled).toBe(false);
});

describe("Stardew packs", () => {
 it("reviews the correct target, confirms changes and keeps game groups separate after restart", async () => {
  const root="D:/SteamLibrary/steamapps/common/Stardew Valley";
  const result={version:"1.6.15-nstut.1",components:[
    {name:"SMAPI", installed:null,target:"4.5.2", changes:4},
    {name:"Simple Logistics", installed:"0.9.2",target:"0.10.0",changes:2}
  ], removals:[{id:"Old.Author",version:"1.2.0",folder:"Mods/Nested/Retired",files:2}], changes:8, fingerprint:"checked-files", launcher:root+"/StardewModdingAPI.exe", backup:root+"/.modpack-manager/test"};
  mocks.invoke.mockResolvedValue("1.6.15-nstut.2").mockResolvedValueOnce(root).mockResolvedValueOnce(result).mockResolvedValueOnce(result);
  localStorage.setItem(PACKS_KEY,JSON.stringify([{root:"D:/Minecraft"}]));
  const app=render(<App />);
  fireEvent.click(screen.getByRole("button",{name:"Add pack"}));
  fireEvent.click(screen.getByRole("button",{name:/Stardew Valley/}));
  fireEvent.click(screen.getByRole("button",{name:/Install new pack/}));
  await screen.findByText(root);
  fireEvent.click(screen.getByRole("button",{name:"Review pack"}));
  await screen.findByText("Simple Logistics");
  expect(screen.getByText("Mods/Nested/Retired")).toBeTruthy();
  expect(screen.getByText(/Remove from Mods and back up/)).toBeTruthy();
  expect(mocks.invoke).toHaveBeenLastCalledWith("stardew_pack",{root,expected:null});
  fireEvent.click(screen.getByRole("button",{name:"Install pack"}));
  await screen.findByText("Installation complete.");
  expect(screen.getByText("Moved to backup: Old.Author")).toBeTruthy();
  expect(mocks.invoke).toHaveBeenNthCalledWith(3,"stardew_pack",{root,expected:"checked-files"});
  fireEvent.click(screen.getByRole("button",{name:"View library"}));
  app.unmount();
  render(<App />);
  expect(within(screen.getByRole("region",{name:"Minecraft"})).getByText("TerraFirmaGreg")).toBeTruthy();
  expect(within(screen.getByRole("region",{name:"Stardew Valley"})).getByText("Simple Logistics 0.10.0")).toBeTruthy();
  expect(await screen.findByRole("button",{name:"Review update"})).toBeTruthy();
  expect(mocks.plan).not.toHaveBeenCalledWith(root);
 });
 const sample={
  version:"1.6.15-nstut.4",components:[{name:"Simple Logistics", installed:null,target:"0.10.0",changes:2}],
  changes:2,fingerprint:"checked",launcher:"/game/StardewValley",backup:"/game/.modpack-manager/backup"
 };
 it("links a partial Stardew installation read-only and shows its own mods and history after restart", async () => {
  const root="/games/valley";
  mocks.invoke.mockImplementation(async cmd => cmd==="stardew_defaults" ? root : cmd==="latest_stardew" ? sample.version : sample);
  localStorage.setItem(ACTIVITY_KEY,JSON.stringify([{id:"old",title:"Minecraft event",root,detail:"",status:"success",at:"2026-01-01"}]));
  render(<App />);
  fireEvent.click(screen.getByRole("button",{name:"Add pack"}));
  fireEvent.click(screen.getByRole("button",{name:/Stardew Valley/}));
  fireEvent.click(screen.getByRole("button",{name:/Use existing installation/}));
  await screen.findByText(root);
  fireEvent.click(screen.getByText("Review pack"));
  fireEvent.click(await screen.findByText("Add installation"));
  expect(mocks.invoke.mock.calls.filter(([cmd]) => cmd==="stardew_pack")).toEqual([["stardew_pack",{root,expected:null}]]);
  expect(localStorage.getItem(ROOT_KEY)).toBeNull();
  cleanup();
  render(<App />);
  expect(await screen.findByText("Review changes")).toBeTruthy();
  expect(screen.queryByText("Simple Logistics 0.10.0")).toBeNull();
  fireEvent.click(screen.getByText("Details →"));
  fireEvent.click(screen.getByRole("tab",{name:"Mods"}));
  expect(screen.getByText("Missing")).toBeTruthy();
  fireEvent.click(screen.getByRole("tab",{name:"Update history"}));
  expect(screen.getByText(/Linked existing installation/)).toBeTruthy();
  expect(screen.queryByText("Minecraft event")).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"Review changes"}));
  fireEvent.click(screen.getByText("Cancel"));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(mocks.plan).not.toHaveBeenCalled();
 });
 it("keeps launch and backup details after a successful install with unavailable library storage", async () => {
  const storage=Storage.prototype.setItem;
  const spy=vi.spyOn(Storage.prototype,"setItem").mockImplementation(function(this: Storage,key,value){
   if (key==="modpack-manager.stardew") throw new Error("quota");
   storage.call(this,key,value);
  });
  try {
   mocks.invoke.mockResolvedValueOnce("/game").mockResolvedValueOnce(sample).mockResolvedValueOnce(sample);
   render(<App />);
   fireEvent.click(screen.getByRole("button",{name:"Add pack"}));
   fireEvent.click(screen.getByRole("button",{name:/Stardew Valley/}));
  fireEvent.click(screen.getByRole("button",{name:/Install new pack/}));
   await screen.findByText("/game");
   fireEvent.click(screen.getByRole("button",{name:"Review pack"}));
   fireEvent.click(await screen.findByRole("button",{name:"Install pack"}));
   await screen.findByText("Installation complete.");
   expect(screen.getByText(/could not save the library/)).toBeTruthy();
   expect(screen.getByText(sample.backup)).toBeTruthy();
   expect(screen.getByText(sample.launcher)).toBeTruthy();
   expect(JSON.parse(localStorage.getItem(ACTIVITY_KEY)!)[0].status).toBe("success");
   fireEvent.click(screen.getByRole("button",{name:"View library"}));
   expect((screen.getByRole("button",{name:"Add pack"}) as HTMLButtonElement).disabled).toBe(false);
  } finally { spy.mockRestore(); }
 });
 it("replaces only the edited folder and resets review if the folder changes", async () => {
  const farm={root:"/old",launcher:"/old/StardewValley",version:sample.version,logistics:"0.10.0"};
  localStorage.setItem("modpack-manager.stardew",JSON.stringify([farm,farm]));
  mocks.invoke.mockImplementation(async cmd=>cmd==="latest_stardew"?sample.version:sample);
  mocks.open.mockResolvedValue("/game");
  render(<App />);
  fireEvent.click(await screen.findByRole("button",{name:"Check or repair"}));
  fireEvent.click(screen.getByRole("button",{name:"Review pack"}));
  await screen.findByRole("button",{name:"Apply changes"});
  fireEvent.click(screen.getByRole("button",{name:"Choose folder"}));
  await screen.findByText(/replace the previous folder/);
  fireEvent.click(screen.getByRole("button",{name:"Review pack"}));
  fireEvent.click(await screen.findByRole("button",{name:"Apply changes"}));
  await screen.findByText("Installation complete.");
  expect(JSON.parse(localStorage.getItem("modpack-manager.stardew")!)).toEqual([{...farm,root:"/game",launcher:sample.launcher,components:[{name:"Simple Logistics",version:"0.10.0"}]}]);
 });
 it("blocks dialog dismissal and app restart during a commit and releases the lock on error", async () => {
  const pending=deferred<typeof sample>();
  const update={version:"2.0.0",close:vi.fn().mockResolvedValue(undefined),downloadAndInstall:vi.fn()};
  mocks.check.mockResolvedValue(update);
  mocks.invoke.mockResolvedValueOnce("/game").mockResolvedValueOnce(sample).mockReturnValueOnce(pending.promise);
  const app=render(<App />);
  fireEvent.click(screen.getByRole("button",{name:"Add pack"}));
  fireEvent.click(screen.getByRole("button",{name:/Stardew Valley/}));
  fireEvent.click(screen.getByRole("button",{name:/Install new pack/}));
  await screen.findByText("/game");
  fireEvent.click(screen.getByRole("button",{name:"Review pack"}));
  fireEvent.click(await screen.findByRole("button",{name:"Install pack"}));
  const close=screen.getByRole("button",{name:"Close Add pack"}) as HTMLButtonElement;
  expect(close.disabled).toBe(true);
  expect(fireEvent(screen.getByRole("dialog"),new Event("cancel",{cancelable:true}))).toBe(false);
  fireEvent.click(screen.getByRole("button",{name:/Settings/}));
  const restart=await screen.findByRole("button",{name:"Update app and restart"}) as HTMLButtonElement;
  expect(restart.disabled).toBe(true);
  fireEvent.click(restart);
  expect(update.downloadAndInstall).not.toHaveBeenCalled();
  await act(async()=>pending.resolve({...sample,components:[]}));
  await screen.findByText(/contains no components/);
  expect(close.disabled).toBe(false);
  fireEvent.click(close);
  expect(restart.disabled).toBe(false);
  app.unmount();
  expect(update.close).toHaveBeenCalledTimes(1);
 });
});

describe("Multi-game library",()=>{
 const root="/instances/TFG/.minecraft";
 const farm={root:"/games/Valley",launcher:"/games/Valley/StardewValley",version:"old",logistics:"1"};
 beforeEach(()=>{
  localStorage.setItem(PACKS_KEY,JSON.stringify([{root}]));
  localStorage.setItem("modpack-manager.stardew",JSON.stringify([farm]));
  mocks.invoke.mockImplementation(async cmd=>cmd==="latest_stardew"?"new":null);
 });
 it("filters installed packs without duplicating catalog entries and remembers density",async()=>{
  render(<App/>);
  expect(screen.queryByText(/^games$/i)).toBeNull();
  fireEvent.click(screen.getByRole("radio",{name:"Stardew Valley"}));
  expect(screen.queryByRole("region",{name:"Minecraft"})).toBeNull();
  fireEvent.change(screen.getByRole("searchbox",{name:"Search packs"}),{target:{value:"unknown"}});
  fireEvent.click(screen.getByText("Show all packs"));
  expect(screen.getAllByRole("article")).toHaveLength(2);
  expect(screen.queryByText("Discover")).toBeNull();
  expect(screen.queryByText("Downloads")).toBeNull();
  expect(screen.queryByText("Add to library")).toBeNull();
  fireEvent.click(screen.getByText("Settings"));
  fireEvent.click(screen.getByText("Compact"));
  cleanup();render(<App/>);
  expect(document.querySelector(".appShell.compact")).toBeTruthy();
 });
 it("offers only missing packs and starts the chosen game directly",()=>{
  localStorage.removeItem("modpack-manager.stardew");
  render(<App/>);
  expect(screen.getAllByRole("article")).toHaveLength(2);
  expect(screen.getAllByText("Add to library")).toHaveLength(1);
  fireEvent.click(screen.getByRole("button",{name:"Add to library · Portraits & Logistics"}));
  expect(screen.getByRole("dialog",{name:"Stardew Valley"})).toBeTruthy();
  fireEvent.click(screen.getByText("Back"));
  expect(screen.getByRole("dialog",{name:"Choose a game"})).toBeTruthy();
 });
 it.each(["Minecraft","Stardew Valley"])("keeps folder controls on Overview only for %s",game=>{
  render(<App/>);
  fireEvent.click(within(screen.getByRole("region",{name:game})).getByText("Details →"));
  expect(screen.getAllByRole("tab").map(el=>el.textContent)).toEqual(["Overview","Mods","Update history","Backups"]);
  expect(screen.getAllByText("Installation location")).toHaveLength(1);
  expect(screen.getAllByText("Change folder")).toHaveLength(1);
  fireEvent.click(screen.getByRole("tab",{name:"Update history"}));
  expect(screen.queryByText("Installation location")).toBeNull();
  fireEvent.keyDown(screen.getByRole("tab",{selected:true}),{key:"ArrowLeft"});
  expect(document.activeElement).toBe(screen.getByRole("tab",{name:"Mods",selected:true}));
  fireEvent.keyDown(document.activeElement!,{key:"Home"});
  expect(screen.getByRole("tab",{name:"Overview",selected:true})).toBeTruthy();
 });
 it("keeps Stardew details open when a background Minecraft install finishes",async()=>{
  const pending=deferred<{version:string;minecraftRoot:string;instancePath:string;archivePath:string}>();
  mocks.installPlan.mockResolvedValue({version:"2",destination:"/new/TFG",artifactCount:2,minecraftVersion:"1.20.1",forgeVersion:"47"});
  mocks.install.mockReturnValue(pending.promise);
  render(<App/>);
  fireEvent.click(screen.getByRole("button",{name:"Add pack"}));
  const dialog=within(screen.getByRole("dialog"));
  fireEvent.click(dialog.getByRole("button",{name:/Minecraft/}));
  fireEvent.click(dialog.getByRole("button",{name:/Install new/}));
  fireEvent.change(dialog.getByRole("textbox",{name:"Parent folder"}),{target:{value:"/new"}});
  fireEvent.click(dialog.getByText("Continue"));
  fireEvent.click(await dialog.findByText("Install pack"));
  expect(screen.queryByRole("region",{name:"Pack transfers",hidden:true})).toBeNull();
  fireEvent.click(dialog.getByText("Continue in background"));
  expect(screen.getByRole("region",{name:"Pack transfers"})).toBeTruthy();
  fireEvent.click(within(screen.getByRole("region",{name:"Stardew Valley"})).getByText("Details →"));
  fireEvent.click(screen.getByRole("tab",{name:"Mods"}));
  await act(async()=>pending.resolve({version:"2",minecraftRoot:"/new/TFG/.minecraft",instancePath:"/new/TFG",archivePath:"/new/TFG/TFG.zip"}));
  expect(screen.getByRole("tab",{name:"Mods",selected:true})).toBeTruthy();
  expect(screen.getByText("Simple Logistics")).toBeTruthy();
 });
 it("keeps final queue verification visible across pages even when the pack is filtered out",async()=>{
  const verification=deferred<TfgPlanResponse>();
  mocks.plan.mockResolvedValue(plan(root,"2",1));
  mocks.apply.mockImplementation(async()=>{
   mocks.plan.mockReturnValue(verification.promise);
   return {state:state("2"),changedPaths:1};
  });
  render(<App/>);
  fireEvent.click(screen.getByRole("radio",{name:"Minecraft"}));
  fireEvent.click(await screen.findByText("Review all updates"));
  fireEvent.click(await screen.findByText("Apply updates"));
  await screen.findByText("Verifying TerraFirmaGreg");
  fireEvent.click(screen.getByRole("radio",{name:"Stardew Valley"}));
  fireEvent.click(screen.getByRole("button",{name:"Activity"}));
  expect(screen.getByText("Verifying TerraFirmaGreg")).toBeTruthy();
  fireEvent.click(screen.getByText(/View transfer/));
  expect(screen.getByText("Verifying TerraFirmaGreg")).toBeTruthy();
  await act(async()=>verification.resolve(plan(root,"2")));
  expect(screen.queryByText("Verifying TerraFirmaGreg")).toBeNull();
 });
 it("changes the Stardew folder without installing files",async()=>{
  mocks.open.mockResolvedValue("/new-farm");
  mocks.invoke.mockImplementation(async cmd=>cmd==="latest_stardew"?"new":{version:"new",changes:1,launcher:"/new-farm/SMAPI",components:[{name:"Simple Logistics",installed:"1",target:"2"}]});
  render(<App/>);
  fireEvent.click(within(screen.getByRole("region",{name:"Stardew Valley"})).getByText("Details →"));
  fireEvent.click(screen.getByText("Change folder"));
  const dialog=within(screen.getByRole("dialog",{name:"Change installation folder"}));
  fireEvent.click(dialog.getByText("Choose folder"));
  await dialog.findByText("/new-farm");
  fireEvent.click(dialog.getByText("Review pack"));
  fireEvent.click(await dialog.findByText("Change folder"));
  expect(mocks.invoke.mock.calls.filter(([cmd])=>cmd==="stardew_pack")).toEqual([["stardew_pack",{root:"/new-farm",expected:null}]]);
  expect(JSON.parse(localStorage.getItem("modpack-manager.stardew")!).map((f:typeof farm)=>f.root)).toEqual(["/new-farm"]);
 });
 it("queues both games, waits for approval and serializes writes with reviewed fingerprints",async()=>{
  const hold=deferred<{state:ReturnType<typeof state>,changedPaths:number}>();
  let upgraded=false;
  mocks.plan.mockImplementation(async path=>plan(path,"2",upgraded?0:1));
  mocks.apply.mockReturnValue(hold.promise);
  mocks.invoke.mockImplementation(async cmd=>cmd==="latest_stardew"?"new":{
   ...farm,version:"new",changes:3,fingerprint:"proof",removals:[{id:"Old.Mod",version:"1.1.0",files:2,folder:"Mods/Wrapped/Old"}],components:[{name:"Simple Logistics",installed:"1",target:"2"}]});
  render(<App/>);
  await screen.findByText("2 packs have updates");
  fireEvent.click(screen.getByText("Review all updates"));
  await screen.findByText("Apply updates");
  expect(screen.getByText("Remove and back up with settings: Old.Mod 1.1.0 (2 files): Mods/Wrapped/Old").closest("details")).toBeNull();
  expect(screen.getByRole("heading",{name:"Library"})).toBeTruthy();
  expect(screen.getAllByRole("region",{name:"Pack transfers"})).toHaveLength(1);
  expect(screen.queryByText("Review all updates")).toBeNull();
  expect(mocks.apply).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button",{name:"Activity"}));
  fireEvent.click(screen.getByText("View queue"));
  expect(screen.getByRole("heading",{name:"Review updates"})).toBeTruthy();
  fireEvent.click(screen.getByText("Apply updates"));
  expect(screen.getByText("Up next")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"Settings"}));
  fireEvent.click(screen.getByText(/View transfer/));
  expect(screen.getByText("Up next")).toBeTruthy();
  expect(mocks.apply).toHaveBeenCalledWith(root,"2",plan(root,"2",1).plan);
  expect(mocks.invoke.mock.calls.filter(([cmd])=>cmd==="stardew_pack")).toHaveLength(1);
  upgraded=true;
  await act(async()=>hold.resolve({state:state("2"),changedPaths:1}));
  await screen.findByText("2 of 2 updates completed");
  expect(mocks.invoke).toHaveBeenCalledWith("stardew_pack",{root:farm.root,expected:"proof"});
  expect(JSON.parse(localStorage.getItem("modpack-manager.stardew")!)[0].version).toBe("new");
 });
 it("requires confirmation for launch and restoring a snapshot",async()=>{
  mocks.invoke.mockImplementation(async cmd=>cmd==="list_snapshots"?[{id:"123",created:"2026-01-01",bytes:1048576}]:cmd==="latest_stardew"?"old":null);
  render(<App/>);
  fireEvent.click(within(screen.getByRole("region",{name:"Stardew Valley"})).getByText("Details →"));
  fireEvent.click(screen.getByText("Play"));
  expect(mocks.invoke).not.toHaveBeenCalledWith("launch_game",expect.anything());
  fireEvent.click(screen.getByText("Launch game"));
  await screen.findByText("Launcher started");
  expect(mocks.invoke).toHaveBeenCalledWith("launch_game",{root:farm.root,game:"stardew"});
  fireEvent.click(screen.getByRole("tab",{name:"Backups"}));
  fireEvent.click(await screen.findByText("Restore"));
  expect(mocks.invoke).not.toHaveBeenCalledWith("change_snapshot",expect.anything());
  fireEvent.click(screen.getByText("Confirm restore"));
  await screen.findByText(/Snapshot restored/);
  expect(mocks.invoke).toHaveBeenCalledWith("change_snapshot",{root:farm.root,game:"stardew",restore:"123"});
  expect(screen.getByText("Play").hasAttribute("disabled")).toBe(false);
  expect(JSON.parse(localStorage.getItem("modpack-manager.stardew")!)[0].version).toBeNull();
 });
});
