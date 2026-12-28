export const games = {
 minecraft: {
  name: "Minecraft", icon: "cube", pack: "TerraFirmaGreg",
  installStep: "location", existingStep: "existing",
  install: "Create a new TerraFirmaGreg instance with a Prism Launcher import ZIP.",
  existing: "Connect a TerraFirmaGreg instance from Prism, CurseForge, or another launcher.",
 },
 stardew: {
  name: "Stardew Valley", icon: "sprout", pack: "Portraits & Logistics",
  installStep: "stardew", existingStep: "linkFarm",
  install: "Add Portraits & Logistics to your game. Manager installs SMAPI if needed.",
  existing: "Check your Stardew Valley folder and add it without changing game files.",
 },
} as const;
export type Game = keyof typeof games;
export const gameIds = Object.keys(games) as Game[];
