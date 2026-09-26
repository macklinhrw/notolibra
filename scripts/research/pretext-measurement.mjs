import { _electron as electron } from 'playwright';
import { build } from 'esbuild';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import os from 'node:os';
import {writeFile,mkdtemp,rm} from 'node:fs/promises';
const source=process.argv[2];
if(!source) throw new Error('Usage: node scripts/research/pretext-measurement.mjs /path/to/pretext-checkout [result.json]');
const revision=execFileSync('git',['-C',source,'rev-parse','HEAD'],{encoding:'utf8'}).trim();
const temp=await mkdtemp(path.join(os.tmpdir(),'brain-pretext-'));
await build({entryPoints:[path.join(source,'src/layout.ts')],outfile:path.join(temp,'pretext.js'),bundle:true,format:'iife',globalName:'Pretext',platform:'browser'});
await writeFile(path.join(temp,'index.html'),'<!doctype html><html lang="en"><meta charset="utf-8"><script src="pretext.js"></script><body></body></html>');
await writeFile(path.join(temp,'main.cjs'),`const {app,BrowserWindow}=require('electron');app.setPath('userData',${JSON.stringify(path.join(temp,'state'))});app.whenReady().then(()=>{const window=new BrowserWindow({show:false,focusable:false,webPreferences:{backgroundThrottling:false}});window.loadFile(${JSON.stringify(path.join(temp,'index.html'))});});`);
const env={...process.env};delete env.ELECTRON_RUN_AS_NODE;
const app=await electron.launch({args:[path.join(temp,'main.cjs')],env});
try{
 const page=await app.firstWindow();await page.waitForFunction(()=>window.Pretext);
 const results=await page.evaluate(async()=>{
  await document.fonts.ready;
  const {prepare,layout,clearCache}=Pretext;
  const font='19px Georgia',lineHeight=31.35,widths=Array.from({length:32},(_,i)=>320+i*12);
  const paragraphs=Array.from({length:500},(_,i)=>`Passage ${i+1}. Reading is a conversation with an idea. We pause, return to a sentence, and discover a connection we had not noticed before. A useful note begins with that moment of attention. It gives us a place to follow the question, rather than simply collecting another answer.`);
  const stage=document.createElement('div');stage.style.cssText=`font:${font};line-height:${lineHeight}px;overflow-wrap:break-word;position:absolute;left:-10000px;top:0;visibility:hidden`;document.body.append(stage);
  const nodes=paragraphs.map(text=>{const p=document.createElement('div');p.textContent=text;stage.append(p);return p;});
  const stats=values=>{const s=[...values].sort((a,b)=>a-b);return {total:values.reduce((a,b)=>a+b,0),median:s[Math.floor(s.length/2)],p95:s[Math.floor(s.length*.95)],max:s.at(-1)};};
  clearCache();let t=performance.now();const prepared=paragraphs.map(text=>prepare(text,font));const coldPreparationMs=performance.now()-t;
  // Warm the browser and JS paths before the repeated-resize comparison.
  stage.style.width='300px';stage.offsetHeight;for(const p of prepared)layout(p,300,lineHeight);
  const preTimes=[],domTimes=[];let mismatches=0,maxHeightError=0;
  for(const width of widths){
   t=performance.now();const estimates=prepared.map(p=>layout(p,width,lineHeight).height);preTimes.push(performance.now()-t);
   t=performance.now();stage.style.width=`${width}px`;const heights=nodes.map(p=>p.getBoundingClientRect().height);domTimes.push(performance.now()-t);
   heights.forEach((height,i)=>{const error=Math.abs(height-estimates[i]);if(error>1)mismatches++;maxHeightError=Math.max(error,maxHeightError);});
  }
  return {userAgent:navigator.userAgent,paragraphs:paragraphs.length,characters:paragraphs.reduce((n,p)=>n+p.length,0),font,lineHeight,widths,coldPreparationMs,cachedPretextMs:stats(preTimes),batchedDomReflowMs:stats(domTimes),comparisons:paragraphs.length*widths.length,heightErrorsOver1px:mismatches,maxHeightErrorPx:maxHeightError,note:'Plain English text, measurement only. No EPUB pagination, images, rich inline styles, painting, selection or anchoring. DOM writes are batched before reads.'};
 });
 const report={revision,...results};console.log(JSON.stringify(report,null,2));if(process.argv[3])await writeFile(process.argv[3],JSON.stringify(report,null,2)+'\n');
}finally{await app.close();await rm(temp,{recursive:true,force:true});}
