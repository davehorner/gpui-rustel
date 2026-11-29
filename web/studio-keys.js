// Compact navigation keys for touch devices and desktop Studio.
export function mountStudioKeys(root,toggle,{press,showKeyboard,hideKeyboard}){
  const panel=document.createElement('div');panel.id='studio-keypad';panel.hidden=true;panel.setAttribute('role','group');panel.setAttribute('aria-label','Studio navigation keys');
  panel.style.cssText='position:absolute;right:12px;bottom:12px;z-index:5000;padding:8px;background:#182638ed;border:1px solid #58718c;border-radius:8px;box-shadow:0 4px 20px #0008';
  const grid=document.createElement('div');grid.style.cssText='display:grid;grid-template-columns:repeat(3,44px);gap:4px';panel.append(grid);
  let repeatTimer;
  const stop=()=>{clearTimeout(repeatTimer);repeatTimer=undefined;};
  const buttons=[];
  for(const [label,key,bits,column,row] of [['Esc','Escape',0,1,1],['Tab','Tab',0,3,1],['↑','ArrowUp',0,2,1],['←','ArrowLeft',0,1,2],['↓','ArrowDown',0,2,2],['→','ArrowRight',0,3,2],['Ctrl+Enter','Enter',2,1,3]]){
    const arrow=key.startsWith('Arrow');
    const button=document.createElement('button');button.type='button';button.textContent=label;button.setAttribute('aria-label',key==='Enter'?'Evaluate score (Ctrl+Enter)':key.replace('Arrow','Arrow '));
    button.style.cssText=`min-width:44px;min-height:40px;padding:4px;grid-column:${column}${key==='Enter'?' / span 3':''};grid-row:${row};font-size:14px;touch-action:none;user-select:none`;
    button.onpointerdown=event=>{
      event.preventDefault();event.stopPropagation();stop();
      if(event.button!==undefined&&event.button!==0)return;
      if(arrow){
        button.setPointerCapture?.(event.pointerId);press(key,bits);
        const repeat=()=>{press(key,bits);repeatTimer=setTimeout(repeat,75);};
        repeatTimer=setTimeout(repeat,350);
      }
    };
    button.onpointerup=stop;button.onpointercancel=stop;button.onlostpointercapture=stop;
    button.onclick=event=>{event.stopPropagation();if(!arrow||!event.detail)press(key,bits);};
    grid.append(button);buttons.push(button);
  }
  globalThis.window?.addEventListener('blur',stop);
  globalThis.window?.addEventListener('pagehide',stop);
  document.addEventListener?.('visibilitychange',()=>{if(document.hidden)stop();});
  root.append(panel);toggle.setAttribute('aria-controls',panel.id);toggle.setAttribute('aria-expanded','false');
  toggle.onclick=()=>{stop();panel.hidden=!panel.hidden;toggle.setAttribute('aria-expanded',String(!panel.hidden));if(panel.hidden)hideKeyboard();else showKeyboard();};
  return {panel,buttons,stop};
}
