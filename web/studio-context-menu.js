// Keep editor selection in WASM; opening this DOM menu never sends a mouse edit.
export function mountStudioContextMenu(root,{targets,copy,paste,evaluate,runLine,focus}){
  const style=document.createElement('style');
  style.textContent='.studio-context-menu{position:fixed;z-index:100000;min-width:230px;padding:5px;background:#18202d;border:1px solid #52647d;border-radius:7px;box-shadow:0 8px 26px #0008;font:14px system-ui}.studio-context-menu[hidden]{display:none}.studio-context-menu button{display:flex!important;justify-content:space-between;gap:24px;width:100%;min-height:40px;text-align:left;border:0!important;background:transparent!important;border-radius:4px!important}.studio-context-menu button:hover,.studio-context-menu button:focus-visible{background:#334865!important;outline:2px solid #75a7ee;outline-offset:-2px}.studio-context-menu kbd{color:#b3c5dd;font:12px system-ui;align-self:center}';
  document.head.append(style);
  const menu=document.createElement('div');menu.className='studio-context-menu';menu.setAttribute('role','menu');menu.setAttribute('aria-label','Studio editor');menu.hidden=true;root.append(menu);
  const close=(restore=false)=>{if(menu.hidden)return;menu.hidden=true;if(restore)focus();};
  for(const [label,shortcut,action] of [['Copy','Ctrl+C',copy],['Paste','Ctrl+V',paste],['Run line','Alt+Enter',runLine],['Run score','Ctrl+Enter',evaluate]]){
    const button=document.createElement('button');button.type='button';button.setAttribute('role','menuitem');button.setAttribute('aria-keyshortcuts',shortcut.replace('Ctrl','Control'));
    const text=document.createElement('span');text.textContent=label;const key=document.createElement('kbd');key.textContent=shortcut;button.append(text,key);
    button.onclick=()=>{close(true);action();};menu.append(button);
  }
  const buttons=Array.from(menu.querySelectorAll('button'));
  const open=e=>{
    e.preventDefault();e.stopPropagation();menu.hidden=false;
    const bounds=menu.getBoundingClientRect(),target=e.currentTarget.getBoundingClientRect();
    const x=e.clientX||target.left+Math.min(48,target.width/2),y=e.clientY||target.top+Math.min(48,target.height/2);
    const viewport=window.visualViewport,left=viewport?.offsetLeft||0,top=viewport?.offsetTop||0;
    menu.style.left=`${Math.max(left+8,Math.min(x,left+(viewport?.width||innerWidth)-bounds.width-8))}px`;
    menu.style.top=`${Math.max(top+8,Math.min(y,top+(viewport?.height||innerHeight)-bounds.height-8))}px`;
    buttons[0].focus({preventScroll:true});
  };
  const outside=e=>{if(!menu.contains(e.target))close();};
  const dismiss=()=>close();
  const openFromKeyboard=e=>{if(e.key==='ContextMenu'||(e.key==='F10'&&e.shiftKey))open(e);};
  menu.addEventListener('pointerdown',e=>e.stopPropagation());
  menu.addEventListener('contextmenu',e=>{e.preventDefault();e.stopPropagation();});
  menu.addEventListener('keydown',e=>{
    if(e.key==='Escape'||e.key==='Tab'){e.preventDefault();e.stopPropagation();close(true);return;}
    if(e.key==='Enter'&&(e.ctrlKey||e.metaKey)){e.preventDefault();e.stopPropagation();close(true);evaluate();return;}
    if(e.key==='Enter'&&e.altKey){e.preventDefault();e.stopPropagation();close(true);runLine();return;}
    if(['ArrowUp','ArrowDown','Home','End'].includes(e.key)){
      e.preventDefault();e.stopPropagation();let index=buttons.indexOf(document.activeElement);
      index=e.key==='Home'?0:e.key==='End'?buttons.length-1:(index+(e.key==='ArrowUp'?-1:1)+buttons.length)%buttons.length;
      buttons[index].focus({preventScroll:true});
    }
  });
  for(const target of targets){target.addEventListener('contextmenu',open);target.addEventListener('keydown',openFromKeyboard,true);}
  document.addEventListener('pointerdown',outside,true);window.addEventListener('blur',dismiss);window.addEventListener('resize',dismiss);
  return {close,dispose(){close();for(const target of targets){target.removeEventListener('contextmenu',open);target.removeEventListener('keydown',openFromKeyboard,true);}document.removeEventListener('pointerdown',outside,true);window.removeEventListener('blur',dismiss);window.removeEventListener('resize',dismiss);menu.remove();style.remove();}};
}
