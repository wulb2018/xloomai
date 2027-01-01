// Optional WinForms provider. The UI thread owns all controls. Only the
// stdin pump waits for a request. Closing the pipe stops the application.
using System;
using System.Collections.Generic;
using System.Collections.Concurrent;
using System.Drawing;
using System.Text;
using System.Windows.Forms;
using System.Web.Script.Serialization;
using System.Threading;
using System.Runtime.InteropServices;
using D=System.Collections.Generic.Dictionary<string,object>;

sealed class Edit : TextBox {
    [DllImport("imm32.dll")] static extern IntPtr ImmGetContext(IntPtr window);
    [DllImport("imm32.dll")] static extern bool ImmReleaseContext(IntPtr window,IntPtr context);
    [DllImport("imm32.dll")] static extern int ImmGetCompositionStringW(IntPtr handle,uint kind,byte[] buffer,int size);
    public Action<string> Preview;
    public bool Composing;
    protected override void WndProc(ref Message m) {
        // Block ambient clipboard commands. They require an explicit perform.
        if(m.Msg>=0x300 && m.Msg<=0x302) return;
        if(m.Msg==0x10d) Composing=true;
        if(m.Msg==0x10f && (m.LParam.ToInt64()&8)!=0) {
            IntPtr c=ImmGetContext(Handle);
            if(c!=IntPtr.Zero)try{
                byte[] buf=new byte[131072];
                int n=ImmGetCompositionStringW(c,8,buf,buf.Length);
                if(n>=0&&n<=buf.Length)Preview(Encoding.Unicode.GetString(buf,0,n));
            }finally{ImmReleaseContext(Handle,c);}
        }
        base.WndProc(ref m);
        if(m.Msg==0x10e){Composing=false;Preview("");}
    }
}
sealed class Window:Form {
    public long Id,Rev;
    public bool Ending,Busy;
    public Queue<D> Pending=new Queue<D>();
    public bool Overflow;
    public Dictionary<int,Control> Items=new Dictionary<int,Control>();
    public double ScaleFactor=1;
    public Window(long id,string title,int w,int h) {
        Id=id;Text=title;AutoScaleMode=AutoScaleMode.None;
        Font=SystemFonts.MessageBoxFont;
        using(Graphics g=CreateGraphics()){ScaleFactor=g.DpiX/96.0;}
        ClientSize=new Size(Px(w),Px(h));
        FormClosing+=(s,e)=>{if(!Ending){e.Cancel=true;Emit("request");}};
        Activated+=(s,e)=>Emit("focus","flag",true);
        Deactivate+=(s,e)=>Emit("focus","flag",false);
        ClientSizeChanged+=(s,e)=>ResizeNotice();
        KeyPreview=true;
        KeyDown+=(s,e)=>{
            Edit edit=ActiveControl as Edit;
            if(edit!=null&&edit.Composing)return;
            if(e.Control&&(e.KeyCode==Keys.A||e.KeyCode==Keys.C||e.KeyCode==Keys.V)){
                Emit("key","text","Ctrl+"+e.KeyCode.ToString());e.SuppressKeyPress=true;
            }
        };
    }
    int Px(long n){return (int)Math.Round(n*ScaleFactor);}
    protected override bool ProcessCmdKey(ref Message m,Keys key){
        if(key==Keys.Tab){Emit("key","text","Tab");return true;}
        return base.ProcessCmdKey(ref m,key);
    }
    protected override void WndProc(ref Message m){
        if(m.Msg==0x02e0){
            ScaleFactor=(m.WParam.ToInt64()&65535)/96.0;
            Rectangle r=Rectangle.FromLTRB(Marshal.ReadInt32(m.LParam),Marshal.ReadInt32(m.LParam,4),Marshal.ReadInt32(m.LParam,8),Marshal.ReadInt32(m.LParam,12));
            Bounds=r;ResizeNotice();return;
        }
        base.WndProc(ref m);
    }
    public void ResizeNotice(){
        if(ClientSize.Width>0&&ClientSize.Height>0)Emit("resize","w",(long)Math.Round(ClientSize.Width/ScaleFactor),"h",(long)Math.Round(ClientSize.Height/ScaleFactor),"scale",(long)Math.Round(ScaleFactor*1000));
    }
    public void Emit(string kind,params object[] args){
        if(Busy||Ending)return;
        if(Pending.Count>=256){Overflow=true;return;}
        D e=new D{{"id",Id},{"rev",Rev},{"kind",kind}};
        for(int i=0;i<args.Length;i+=2)e.Add((string)args[i],args[i+1]);
        Pending.Enqueue(e);
    }
    static string Normal(string v){return v.Replace("\r\n","\n");}
    static int Scalars(string v,int units){
        int n=0;
        for(int i=0;i<units&&i<v.Length;i++,n++)
            if((char.IsHighSurrogate(v[i])&&i+1<v.Length&&char.IsLowSurrogate(v[i+1]))||(v[i]=='\r'&&i+1<v.Length&&v[i+1]=='\n'))i++;
        return n;
    }
    static int Units(string v,long count){
        int i=0;
        while(i<v.Length&&count-->0){
            if((char.IsHighSurrogate(v[i])&&i+1<v.Length&&char.IsLowSurrogate(v[i+1]))||(v[i]=='\r'&&i+1<v.Length&&v[i+1]=='\n'))i++;
            i++;
        }
        return i;
    }
    void Selection(Edit edit){
        Emit("select","a",Scalars(edit.Text,edit.SelectionStart),"b",Scalars(edit.Text,edit.SelectionStart+edit.SelectionLength));
    }
    Edit Editor(){
        Edit e=new Edit{Multiline=true,AcceptsReturn=true,ScrollBars=ScrollBars.Vertical,MaxLength=65536,ShortcutsEnabled=false};
        e.Preview=s=>Emit("compose","text",s);
        e.MouseUp+=(s,a)=>Selection(e);
        e.KeyUp+=(s,a)=>{if(a.KeyCode==Keys.Left||a.KeyCode==Keys.Right||a.KeyCode==Keys.Up||a.KeyCode==Keys.Down||a.KeyCode==Keys.Home||a.KeyCode==Keys.End)Selection(e);};
        e.TextChanged+=(s,a)=>{
            string old=(string)e.Tag??"",v=Normal(e.Text);e.Tag=v;
            if(Busy||old==v)return;
            if(Encoding.UTF8.GetByteCount(v)>65536){
                Busy=true;try{e.Text=old.Replace("\n","\r\n");}finally{Busy=false;}return;
            }
            int start=0,end=0;
            while(start<old.Length&&start<v.Length&&old[start]==v[start])start++;
            if(start>0&&char.IsHighSurrogate(old[start-1]))start--;
            while(end<old.Length-start&&end<v.Length-start&&old[old.Length-1-end]==v[v.Length-1-end])end++;
            if(end>0&&char.IsLowSurrogate(old[old.Length-end]))end--;
            // A native replacement may report deletion and insertion separately.
            int left=Scalars(old,start),right=Scalars(old,old.Length-end);
            string text=v.Substring(start,v.Length-start-end);
            if(left==right&&text.Length>0&&Pending.Count>=2){
                D[] q=Pending.ToArray();
                D range=q[q.Length-2],last=q[q.Length-1];
                if((string)range["kind"]=="select"&&(string)last["kind"]=="commit"
                    &&Equals(last["rev"],Rev)&&Equals(range["rev"],Rev)
                    &&(int)range["a"]==left&&(int)range["b"]>left&&(string)last["text"]==""){
                    last["text"]=text;
                    return;
                }
            }
            Emit("select","a",left,"b",right);
            Emit("commit","text",text);
        };
        return e;
    }
    static int Num(object n){return Convert.ToInt32(n);}
    Control Make(int role){
        if(role==2)return Editor();
        if(role==0||role==1)return new Button();
        Label label=new Label{AutoEllipsis=true};
        if(role==3)label.MouseWheel+=(s,e)=>Emit("scroll","first",Math.Max(0,Num(label.Tag)-Math.Sign(e.Delta)));
        return label;
    }
    public void Present(D frame){
        long rev=Convert.ToInt64(frame["rev"]);if(rev<=Rev)throw new InvalidOperationException();
        HashSet<int> seen=new HashSet<int>();SuspendLayout();Busy=true;
        try{
            foreach(D item in (System.Collections.IList)frame["controls"]){
                int key=Num(item["key"]),role=Num(item["role"]);seen.Add(key);
                Control c;
                if(Items.TryGetValue(key,out c)&&c.Name!=role.ToString()){c.Dispose();Items.Remove(key);c=null;}
                if(c==null){c=Make(role);c.Name=role.ToString();Items.Add(key,c);Controls.Add(c);}
                c.AccessibleName=(string)item["name"];c.Enabled=(bool)item["enabled"];
                var r=(System.Collections.IList)item["rect"];c.SetBounds(Px(Num(r[0])),Px(Num(r[1])),Px(Num(r[2])),Px(Num(r[3])));
                bool dark=Num(frame["theme"])==2&&!SystemInformation.HighContrast;
                c.BackColor=dark?Color.FromArgb(35,35,35):SystemColors.Window;
                c.ForeColor=dark?Color.White:SystemColors.WindowText;
                if(role==2){
                    Edit edit=(Edit)c;var data=(System.Collections.IList)item["data"];string value=(string)data[0];
                    if(!edit.Composing&&!Array.Exists(Pending.ToArray(),ev=>(string)ev["kind"]=="commit")){
                        if(Normal(edit.Text)!=value)edit.Text=value.Replace("\n","\r\n");
                        int a=Units(edit.Text,Num(data[1])),b=Units(edit.Text,Num(data[2]));
                        edit.Select(Math.Min(a,b),Math.Abs(a-b));
                    }
                }else if(role<=1){
                    Button button=(Button)c;button.Text=c.AccessibleName;
                    if(role==1){
                        if(button.Tag==null)button.Click+=(s,e)=>Emit("invoke","cmd",(int)button.Tag);
                        button.Tag=Num(item["data"]);
                    }else{
                        if(button.ContextMenuStrip==null){
                            button.ContextMenuStrip=new ContextMenuStrip();
                            button.Click+=(s,e)=>button.ContextMenuStrip.Show(button,0,button.Height);
                        }
                        var menu=button.ContextMenuStrip;
                        if(!menu.Visible){
                            while(menu.Items.Count>0)menu.Items[0].Dispose();
                            foreach(object val in (System.Collections.IList)item["data"]){
                                int cmd=Num(val);
                                menu.Items.Add(new string[]{"Select All","Copy","Paste","Clear","Close"}[cmd],null,(s,e)=>Emit("invoke","cmd",cmd));
                            }
                        }
                    }
                }else{
                    if(role==3)c.Tag=item["first"];
                    c.Text=(string)item["data"];
                }
            }
            foreach(int key in new List<int>(Items.Keys))if(!seen.Contains(key)){Items[key].Dispose();Items.Remove(key);}
            Rev=rev;Control focus;
            if(Items.TryGetValue(Num(frame["focus"]),out focus)&&ContainsFocus&&!focus.Focused)focus.Focus();
        }finally{Busy=false;ResumeLayout();}
    }
}

static class Native {
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    static List<Window> windows=new List<Window>();
    static int cursor;
    static bool hidden,clipboard,dialogs;
    static NotifyIcon tray;
    static object Run(D req){
        string op=(string)req["op"];
        if(op=="init"){
            hidden=(bool)req["hidden"];clipboard=(bool)req["clipboard"];dialogs=(bool)req["dialogs"];
            if(!hidden && req.ContainsKey("tray") && (bool)req["tray"]){
                tray=new NotifyIcon{Text="X",Icon=SystemIcons.Application,Visible=true};
                tray.DoubleClick+=(s,e)=>{
                    foreach(Window w in windows)if(!w.Ending){w.WindowState=FormWindowState.Normal;w.Activate();break;}
                };
                if(req.ContainsKey("notification")&&req["notification"]!=null)
                    tray.ShowBalloonTip(5000,"X",(string)req["notification"],ToolTipIcon.Info);
            }
            return true;
        }
        if(op=="next"){
            for(int i=0;i<windows.Count;i++){
                cursor%=windows.Count;
                Window w=windows[cursor++];
                if(w.Overflow){w.Overflow=false;throw new OverflowException();}
                if(w.Pending.Count>0){
                    D e=w.Pending.Dequeue();
                    if((string)e["kind"]=="closed")windows.Remove(w);
                    return e;
                }
            }
            return null;
        }
        long id=Convert.ToInt64(req["id"]);
        Window win=windows.Find(w=>w.Id==id);
        if(op=="open"&&win==null){
            win=new Window(id,(string)req["title"],Convert.ToInt32(req["w"]),Convert.ToInt32(req["h"]));
            windows.Add(win);
            if(!hidden)win.Show();
            win.ResizeNotice();return true;
        }
        if(win==null||win.Ending)throw new InvalidOperationException();
        if(op=="close"){
            win.Pending.Clear();win.Overflow=false;win.Emit("closed");win.Ending=true;win.Close();win.Dispose();return true;
        }
        if(op=="present"){win.Present(req);return true;}
        if(op=="perform"&&win.Rev==Convert.ToInt64(req["rev"])&&!hidden&&win.ContainsFocus&&GetForegroundWindow()==win.Handle){
            int action=Convert.ToInt32(req["effect"]);
            if(action==1&&clipboard){
                string text=(string)req["text"];if(text.Length>0)Clipboard.SetText(text);
            }else if(action==2&&clipboard){
                string value=Clipboard.GetText().Replace("\r\n","\n");
                if(Encoding.UTF8.GetByteCount(value)>65536)throw new OverflowException();
                win.Emit("pasted","text",value);
            }else if(action==3&&dialogs){
                bool discard=MessageBox.Show(win,"Discard unsaved changes?","Close window",MessageBoxButtons.YesNo,MessageBoxIcon.Question,MessageBoxDefaultButton.Button2)==DialogResult.Yes;
                win.Emit("answer","flag",discard);
            }else throw new InvalidOperationException();
            return true;
        }
        throw new InvalidOperationException();
    }
    [STAThread] static void Main(){
        try{SetProcessDpiAwarenessContext(new IntPtr(-4));}catch(EntryPointNotFoundException){}
        Application.EnableVisualStyles();
        var reader=new System.IO.StreamReader(Console.OpenStandardInput(),new UTF8Encoding(false));
        var writer=new System.IO.StreamWriter(Console.OpenStandardOutput(),new UTF8Encoding(false)){AutoFlush=true};
        var json=new JavaScriptSerializer{MaxJsonLength=1048576};
        var control=new Control();control.CreateControl();
        IntPtr ready=control.Handle;
        Thread pump=new Thread(()=>{
            try{
                string line;
                while((line=reader.ReadLine())!=null){
                    D request=json.Deserialize<D>(line);
                    string reply=(string)control.Invoke(new Func<string>(()=>{
                        try{return json.Serialize(new {ok=Run(request)});}
                        catch(OverflowException){return json.Serialize(new {error="overflow"});}
                        catch(Exception){return json.Serialize(new {error="denied"});}
                    }));
                    writer.WriteLine(reply);
                }
            }finally{control.BeginInvoke(new Action(Application.ExitThread));}
        });
        pump.IsBackground=true;pump.Start();
        Application.Run();
        if(tray!=null)tray.Dispose();
    }
}
