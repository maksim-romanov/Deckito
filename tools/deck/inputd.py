import os, sys, time
from evdev import UInput, ecodes as e, AbsInfo
kb_keys=[getattr(e,n) for n in dir(e) if n.startswith("KEY_")][:0]
keys=[e.KEY_F15,e.KEY_ENTER,e.KEY_SPACE,e.KEY_ESC,e.KEY_UP,e.KEY_DOWN,e.KEY_LEFT,e.KEY_RIGHT,e.KEY_TAB,e.KEY_W,e.KEY_A,e.KEY_S,e.KEY_D,e.KEY_E,e.KEY_Q,e.KEY_F,e.KEY_R,e.KEY_LEFTSHIFT,e.KEY_LEFTCTRL,e.KEY_BACKSPACE,e.KEY_1,e.KEY_2,e.KEY_3,e.KEY_4,e.KEY_5,e.KEY_X,e.KEY_C,e.KEY_V,e.KEY_Z,e.KEY_M,e.KEY_I,e.KEY_B,e.KEY_G,e.KEY_H]
kb=UInput({e.EV_KEY:keys},name="deckfg-kb")
pad=None
path="/tmp/inputd.fifo"
if os.path.exists(path): os.unlink(path)
os.mkfifo(path)
print("ready",flush=True)
while True:
    with open(path) as f:
        for line in f:
            p=line.split()
            if not p: continue
            try:
                if p[0]=="key":
                    code=getattr(e,"KEY_"+p[1].upper()); hold=float(p[2]) if len(p)>2 else 0.1
                    kb.write(e.EV_KEY,code,1); kb.syn(); time.sleep(hold); kb.write(e.EV_KEY,code,0); kb.syn()
                elif p[0]=="btn":
                    code=getattr(e,"BTN_"+p[1].upper()); hold=float(p[2]) if len(p)>2 else 0.1
                    pad.write(e.EV_KEY,code,1); pad.syn(); time.sleep(hold); pad.write(e.EV_KEY,code,0); pad.syn()
                elif p[0]=="axis":
                    code=getattr(e,"ABS_"+p[1].upper()); val=int(p[2]); hold=float(p[3]) if len(p)>3 else 0.3
                    pad.write(e.EV_ABS,code,val); pad.syn(); time.sleep(hold); pad.write(e.EV_ABS,code,0); pad.syn()
                elif p[0]=="hat":
                    code=getattr(e,"ABS_HAT0"+p[1].upper()); val=int(p[2]); hold=float(p[3]) if len(p)>3 else 0.1
                    pad.write(e.EV_ABS,code,val); pad.syn(); time.sleep(hold); pad.write(e.EV_ABS,code,0); pad.syn()
                elif p[0]=="trigger":
                    code=getattr(e,"ABS_"+p[1].upper()); hold=float(p[2]) if len(p)>2 else 0.2
                    pad.write(e.EV_ABS,code,255); pad.syn(); time.sleep(hold); pad.write(e.EV_ABS,code,0); pad.syn()
                elif p[0]=="quit": sys.exit(0)
            except Exception as ex:
                print("error",line,ex,flush=True)
