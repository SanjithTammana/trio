#!/bin/sh
# Like restart.sh, and also ends the sandbox's own Trio service: after the window that would start it again.
cd "$(dirname "$0")/.."
powershell -NoProfile -ExecutionPolicy Bypass -File tools/stop.ps1
node -e '
const fs=require("fs"),net=require("net");let j;try{j=JSON.parse(fs.readFileSync("build/sandbox/trio/team/service.json"))}catch{process.exit()}
const s=net.connect(j.port,"127.0.0.1");s.on("error",()=>process.exit());s.on("close",()=>process.exit());setTimeout(()=>process.exit(),4000);
s.write(JSON.stringify({token:j.token,as:"panel"})+"\n"+JSON.stringify({id:1,op:"quit"})+"\n");'
exec sh tools/restart.sh "$@"
