import { useId } from "react";
import type { Game } from "./games";

import tfgCover from "./assets/tfg.png";

export function Landscape({ game }: {game: Game}) {
 const id = useId().replace(/:/g,"");
 if (game === "minecraft") return <img className="landscape" src={tfgCover} alt="" />;
 const colors = ["#574677","#e17968","#ffca83","#b36263","#814a61","#503858","#272942"];
 return <svg className="landscape" viewBox="0 0 600 240" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
  <defs>
   <linearGradient id={id+"sky"} x2="0" y2="1">{colors.slice(0,3).map((color,i)=><stop key={color} offset={i/2} stopColor={color}/>)}</linearGradient>
   <radialGradient id={id+"halo"}><stop stopColor="#ffdf8a" stopOpacity=".62"/><stop offset="1" stopColor="#fff" stopOpacity="0"/></radialGradient>
   <path id={id+"pine"} d="M0 0 -6 12 -3 11 -10 22 -5 21 -13 34 -2 33 -2 40 2 40 2 33 13 34 5 21 10 22 3 11 6 12Z"/>
  </defs>
  <rect width="600" height="240" fill={"url(#"+id+"sky)"}/>
  <circle cx="387" cy="96" r="124" fill={"url(#"+id+"halo)"}/>
  <circle cx="387" cy="96" r="45" fill="#ffe4a0"/>
  {Array.from({length:44},(_,i)=><circle key={i} cx={i*173%602} cy={i*i*17%86} r={i%4===0?1.35:.75} fill="#fff" opacity={.33}/>)}
  <path fill="#fff" opacity=".24" d="M32 57h60l9-6h46l7 6h30l16 4H40zm252 35h55l5-4h23l14 5h47l15 3H280zm165-54h30l20-8h52l9 7h40v4H441z"/>
   <path fill={colors[3]} d="M0 148Q89 73 172 118T319 126Q392 109 457 127T600 85V240H0"/>
   <path fill={colors[4]} d="M0 123Q54 101 146 148T325 155Q408 121 513 133L600 114V240H0"/>
   <path fill="#e89358" d="M0 163Q123 128 292 162T600 140V240H0"/>
   <path fill="#bb5850" d="M0 175Q147 144 281 176L100 219H0"/>
   <g fill={colors[5]}><path d="M0 170Q130 144 271 184T600 152V240H0"/>
    <path d="M159 169v-53l42-33 41 33v56zm-12-52 54-44 54 44h-12l-42-34-42 34zm84-7h48l26 23h-64z"/>
    <path d="M295 159l9-69h16l10 69z"/>
   </g>
   <path fill="#ffcd79" d="M191 110h18v17h-18zm-11 56v-27h16v27zm22 0v-27h16v27zm53-28h17v12h-17zm53-24h7v12h-7z"/>
   <g transform="translate(312 89) rotate(26)" fill={colors[6]}>{[0,90,180,270].map(a=><path key={a} transform={"rotate("+a+")"} d="M-1 0v-52H9V-19H2V0Z"/>)}<circle r="6"/></g>
   <path fill="#ee9e69" d="M600 151Q458 160 329 212L398 240Q475 182 600 160M600 169Q504 192 461 240H495Q549 187 600 178"/>
   <g fill={colors[6]}>{[37,67,107,483,513,551,593].map((x,i)=><g key={x} transform={"translate("+x+" "+(158+(i%3)*10)+")"}><rect x="-4" y="-56" width="8" height="65"/><circle cy="-50" r={22+i%3*9}/><circle cx="-14" cy="-30" r="20"/><circle cx="13" cy="-33" r="18"/></g>)}</g>
  <path fill={colors[6]} d="M0 135Q62 144 137 191T339 226Q492 202 600 147V240H0"/>
  {Array.from({length:24},(_,i)=><use key={i} fill={colors[6]} href={"#"+id+"pine"} transform={"translate("+(i<12?i*14:600-(i-12)*14)+" "+(76+i%12*10+(i*29)%30)+") scale("+(2.9-i%12*.15)+")"}/>)}
  {Array.from({length:38},(_,i)=><circle key={i} cx={i*103%600} cy={205+i*29%35} r={1+i%3} fill={i%2?"#ffaf79":"#ee8086"}/>)}
 </svg>;
}
