---
artboard: v1
---
%%
## Artboard text
Group: Outer group
Image: A.png
In outer

```artboard
{"version":1,"bounds":[-10,-10,370,172.5],"items":[
{"id":"outer","type":"group","z":"a0","added":1,"name":"Outer group","open":true},
{"id":"inner","type":"group","z":"a1","parent":"outer","added":2,"color":"red"},
{"id":"a","type":"image","z":"a2","x":112.35,"y":92.5,"parent":"inner","added":3,"src":"[[A.png]]","w":100,"h":100},
{"id":"b","type":"note","z":"a3","x":300,"y":100,"parent":"outer","added":4,"text":"In outer","w":100,"h":40,"color":"yellow"},
{"id":"empty","type":"group","z":"a4","added":5},
{"2":"y","10":"x","id":"future","type":"video","nested":{"b":1,"a":[1,2,{"z":true}]},"pct":"100\u0025","tick":"\u0060"},
"a bare string",
42.5
]}
```
%%
