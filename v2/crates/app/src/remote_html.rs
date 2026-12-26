//! Embedded dark-glass Phone Remote HTML UI served by [`crate::LiveRuntime`].

pub(crate) const REMOTE_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no">
<title>Zephyr Remote</title>
<style>
:root{--bg:#090d16;--glass:rgba(20,28,44,.78);--border:rgba(130,170,255,.22);--text:#eef3ff;--muted:#93a4c4;--accent:#569cff;--accent-hi:#7cb4ff;--danger:#ef5f67}
*{box-sizing:border-box;-webkit-tap-highlight-color:transparent;user-select:none}
html,body{margin:0;height:100%;background:radial-gradient(circle at 50% 0%,#162440 0%,var(--bg) 60%);color:var(--text);font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif}
.wrap{max-width:420px;margin:0 auto;padding:18px 16px 28px;display:flex;flex-direction:column;gap:16px;min-height:100%}
.hdr{display:flex;align-items:center;justify-content:space-between;padding:12px 16px;background:var(--glass);backdrop-filter:blur(14px);border:1px solid var(--border);border-radius:16px}
.brand{font-weight:700;font-size:17px;letter-spacing:.3px}
.pill{font-size:12px;font-weight:600;padding:4px 10px;border-radius:999px;background:rgba(239,95,103,.18);color:#ff9ba1}
.pill.ok{background:rgba(86,156,255,.2);color:var(--accent-hi)}
.status{display:grid;grid-template-columns:repeat(3,1fr);gap:8px;padding:12px;background:var(--glass);backdrop-filter:blur(14px);border:1px solid var(--border);border-radius:16px;text-align:center}
.stat-k{font-size:10px;text-transform:uppercase;letter-spacing:.6px;color:var(--muted)}
.stat-v{font-size:14px;font-weight:600;margin-top:2px;text-transform:capitalize}
button{appearance:none;border:1px solid var(--border);background:linear-gradient(180deg,rgba(38,52,80,.9),rgba(22,30,48,.92));color:var(--text);border-radius:16px;font-size:15px;font-weight:600;min-height:54px;cursor:pointer;box-shadow:0 4px 14px rgba(0,0,0,.35);transition:transform .08s ease,border-color .12s ease}
button:active{transform:scale(.96);border-color:var(--accent-hi)}
.nav,.media,.vol{display:grid;grid-template-columns:repeat(3,1fr);gap:10px}
.nav{grid-template-columns:repeat(2,1fr)}
.dpad{display:grid;grid-template-columns:repeat(3,1fr);grid-template-rows:repeat(3,68px);gap:10px;padding:14px;background:var(--glass);backdrop-filter:blur(14px);border:1px solid var(--border);border-radius:24px}
.dpad .empty{visibility:hidden}
.ok-btn{background:linear-gradient(180deg,var(--accent-hi),var(--accent));color:#071122;border-color:rgba(255,255,255,.4);font-weight:800;font-size:16px}
.mute.on{border-color:var(--danger);color:#ff9ba1}
.foot{margin-top:auto;text-align:center;font-size:12px;color:var(--muted)}
</style>
</head>
<body>
<div class="wrap">
  <div class="hdr">
    <span class="brand">Zephyr Remote</span>
    <span id="conn" class="pill">Connecting</span>
  </div>
  <div class="status">
    <div><div class="stat-k">Screen</div><div id="st-screen" class="stat-v">home</div></div>
    <div><div class="stat-k">Volume</div><div id="st-vol" class="stat-v">65%</div></div>
    <div><div class="stat-k">Playback</div><div id="st-play" class="stat-v">stopped</div></div>
  </div>
  <div class="nav">
    <button data-key="Back">Back</button>
    <button data-key="Home">Home</button>
  </div>
  <div class="dpad">
    <div class="empty"></div>
    <button data-key="Up">Up</button>
    <div class="empty"></div>
    <button data-key="Left">Left</button>
    <button class="ok-btn" data-key="Select">Select</button>
    <button data-key="Right">Right</button>
    <div class="empty"></div>
    <button data-key="Down">Down</button>
    <div class="empty"></div>
  </div>
  <div class="media">
    <button data-key="Play">Play</button>
    <button data-key="Pause">Pause</button>
    <button data-key="Stop">Stop</button>
  </div>
  <div class="vol">
    <button data-key="VolDown">Vol-</button>
    <button id="btn-mute" class="mute" data-key="Mute">Mute</button>
    <button data-key="VolUp">Vol+</button>
  </div>
  <div id="foot" class="foot">Focus 0 · Frames 0</div>
</div>
<script>
(()=>{
  const conn=document.getElementById('conn');
  const stScreen=document.getElementById('st-screen');
  const stVol=document.getElementById('st-vol');
  const stPlay=document.getElementById('st-play');
  const btnMute=document.getElementById('btn-mute');
  const foot=document.getElementById('foot');
  let ws=null;
  function connect(){
    ws=new WebSocket(`ws://${location.host}/ws`);
    ws.onopen=()=>{conn.textContent='Connected';conn.className='pill ok';};
    ws.onclose=()=>{conn.textContent='Offline';conn.className='pill';setTimeout(connect,1200);};
    ws.onerror=()=>{conn.textContent='Error';conn.className='pill';};
    ws.onmessage=(ev)=>{
      try{
        const s=JSON.parse(ev.data);
        if(s.type!=='state')return;
        stScreen.textContent=s.screen;
        stVol.textContent=s.muted?'Muted':`${s.volume}%`;
        stPlay.textContent=s.playback;
        btnMute.classList.toggle('on',Boolean(s.muted));
        foot.textContent=`Focus ${s.focus} · Frames ${s.frames}`;
      }catch(_){}
    };
  }
  function sendKey(key){
    if(ws&&ws.readyState===WebSocket.OPEN){ws.send(JSON.stringify({key}));}
  }
  document.querySelectorAll('button[data-key]').forEach((b)=>{
    b.addEventListener('click',()=>sendKey(b.dataset.key));
  });
  connect();
})();
</script>
</body>
</html>
"#;
