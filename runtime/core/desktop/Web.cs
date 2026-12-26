// Optional Windows provider for std.web.Browser. Compile with the WebView2 SDK.
// The WinForms STA owns all controls. No filesystem directory is mapped to a URL.
using System;
using System.IO;
using System.Text;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using System.Web.Script.Serialization;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;
using D=System.Collections.Generic.Dictionary<string,object>;

sealed class Page {
    public static D Config;
    public static string Json(object o) {
        return new JavaScriptSerializer{MaxJsonLength=2097152}.Serialize(o);
    }
    public static long Number(object o){return Convert.ToInt64(o);}
    public long Id, Generation;
    public bool Closed, Overflow;
    public Queue<object> Events=new Queue<object>();
    readonly Form top=new Form();
    readonly WebView2 view=new WebView2();
    readonly string profile=Path.Combine(Path.GetTempPath(),"x-web-"+Guid.NewGuid().ToString("N"));
    CoreWebView2 core;
    string origin, entry, script, secret, token;
    bool initial;
    FileStream file;
    long selection;
    OpenFileDialog picker;
    object Document {get{return new {id=Id,generation=Generation};}}
    const string Policy="default-src 'none'; script-src 'self'; style-src 'self'; base-uri 'none'; form-action 'none'; frame-src 'none'; object-src 'none'; connect-src 'none'; worker-src 'none'; frame-ancestors 'none'";
    public string Profile {get{return profile;}}
    public async Task Open(D req) {
        D d=(D)req["document"];
        Id=Number(d["id"]);Generation=Number(d["generation"]);
        origin="https://app"+Id+".invalid/";
        entry=origin+(string)Config["entry"];
        top.Text=(string)req["title"];top.Width=660;top.Height=510;
        top.FormClosed+=(s,e)=>End();
        view.Dock=DockStyle.Fill;
        view.CreationProperties=new CoreWebView2CreationProperties{
            UserDataFolder=profile,IsInPrivateModeEnabled=true,
            AdditionalBrowserArguments="--disable-background-networking --disable-sync --disable-component-update"
        };
        top.Controls.Add(view);
        if(!(bool)Config["hidden"])top.Show();
        IntPtr handle=top.Handle;
        handle=view.Handle;
        await view.EnsureCoreWebView2Async();
        core=view.CoreWebView2;
        if(!core.Profile.IsInPrivateModeEnabled)throw new InvalidOperationException();
        view.AllowExternalDrop=false;
        var settings=core.Settings;
        settings.AreBrowserAcceleratorKeysEnabled=false;
        settings.AreDevToolsEnabled=false;
        settings.AreDefaultContextMenusEnabled=false;
        settings.AreDefaultScriptDialogsEnabled=false;
        settings.AreHostObjectsAllowed=false;
        settings.IsPasswordAutosaveEnabled=false;
        settings.IsGeneralAutofillEnabled=false;
        settings.IsWebMessageEnabled=true;
        core.PermissionRequested+=(s,e)=>{e.State=CoreWebView2PermissionState.Deny;e.Handled=true;};
        core.NewWindowRequested+=(s,e)=>e.Handled=true;
        core.DownloadStarting+=(s,e)=>{e.Cancel=true;e.Handled=true;};
        core.LaunchingExternalUriScheme+=(s,e)=>e.Cancel=true;
        core.FrameNavigationStarting+=(s,e)=>e.Cancel=true;
        core.WindowCloseRequested+=(s,e)=>Close();
        core.ProcessFailed+=(s,e)=>Close();
        core.AddWebResourceRequestedFilter("*",CoreWebView2WebResourceContext.All,CoreWebView2WebResourceRequestSourceKinds.All);
        core.WebResourceRequested+=Resource;
        core.NavigationStarting+=Navigation;
        core.WebMessageReceived+=Receive;
        core.NavigationCompleted+=(s,e)=>{
            if(!e.IsSuccess&&e.WebErrorStatus!=CoreWebView2WebErrorStatus.OperationCanceled)Close();
        };
        await Navigate();
    }
    void Resource(object sender,CoreWebView2WebResourceRequestedEventArgs e) {
        string uri=e.Request.Uri, name=uri.StartsWith(origin,StringComparison.Ordinal)?uri.Substring(origin.Length):"";
        object value;
        if(Closed || e.Request.Method!="GET" || !((D)Config["assets"]).TryGetValue(name,out value)) {
            e.Response=core.Environment.CreateWebResourceResponse(null,403,"Denied","Cache-Control: no-store");
            return;
        }
        string mime=name.EndsWith(".js")?"application/javascript":name.EndsWith(".css")?"text/css":"text/html";
        string headers="Content-Type: "+mime+"; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: "+Policy;
        e.Response=core.Environment.CreateWebResourceResponse(new MemoryStream(Encoding.UTF8.GetBytes((string)value)),200,"OK",headers);
    }
    async Task Navigate(){
        if(script!=null)core.RemoveScriptToExecuteOnDocumentCreated(script);
        secret=Guid.NewGuid().ToString("N");
        string post="(raw,gesture)=>window.chrome.webview.postMessage(['"+secret+"',raw,gesture])";
        string listen="window.chrome.webview.addEventListener('message',e=>dispatch(e.data));";
        string js=((string)Config["bridge"]).Replace("__POST__",post).Replace("__LISTEN__",listen)
            .Replace("__ID__",Id.ToString()).Replace("__GEN__",Generation.ToString()).Replace("__ENTRY__",Json(entry));
        script=await core.AddScriptToExecuteOnDocumentCreatedAsync(js);
        if(Closed)return;
        initial=true;
        core.Navigate(entry);
    }
    void Navigation(object sender,CoreWebView2NavigationStartingEventArgs e) {
        if(!Closed&&initial&&e.Uri==entry&&!e.IsRedirected){initial=false;return;}
        e.Cancel=true;
        if(Closed||secret==null||e.Uri!=entry||e.NavigationKind!=CoreWebView2NavigationKind.Reload)return;
        if(Generation>=9007199254740991L){Close();return;}
        Clear();
        Emit(new {kind="refreshed",document=Document});
        Generation++;secret=null;
        top.BeginInvoke(new Action(async delegate{try{if(!Closed)await Navigate();}catch{Close();}}));
    }
    void Emit(object item){
        if(Events.Count>=64)Overflow=true;
        else Events.Enqueue(item);
    }
    void Receive(object sender,CoreWebView2WebMessageReceivedEventArgs e){
        if(Closed||secret==null||e.Source!=entry||core.Source!=entry)return;
        try{
            string s=e.WebMessageAsJson;
            if(s.Length>800000)return;
            object[] m=new JavaScriptSerializer().Deserialize<object[]>(s);
            if(m.Length!=3||!Equals(m[0],secret)||!(m[1] is string))return;
            Emit(new {kind="incoming",document=Document,raw=(string)m[1],gesture=Equals(m[2],true)&&top.ContainsFocus});
        }catch(ArgumentException){}catch(InvalidOperationException){}
    }
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd,uint command);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd,uint msg,IntPtr w,IntPtr l);
    void Clear(){
        if(picker!=null&&top.IsHandleCreated){
            // GW_ENABLEDPOPUP must still be owned by this form (GW_OWNER).
            IntPtr owner=top.Handle, dialog=GetWindow(owner,6);
            if(dialog!=IntPtr.Zero&&dialog!=owner&&GetWindow(dialog,4)==owner)
                PostMessage(dialog,0x0010,IntPtr.Zero,IntPtr.Zero);
        }
        if(file!=null){file.Dispose();file=null;}
        token=null;selection=0;
        picker=null;
    }
    void Pick(long number){
        if(!(bool)Config["pick"]||!top.ContainsFocus||picker!=null)throw new InvalidOperationException();
        Clear();
        var dialog=new OpenFileDialog{CheckFileExists=true,Multiselect=false,RestoreDirectory=true};
        picker=dialog;
        top.BeginInvoke(new Action(delegate{
            using(dialog){
                if(Closed||picker!=dialog)return;
                try{
                    if(dialog.ShowDialog(top)==DialogResult.OK&&!Closed&&picker==dialog){
                        file=new FileStream(dialog.FileName,FileMode.Open,FileAccess.Read,FileShare.Read);
                        token=Guid.NewGuid().ToString("N");
                    }
                }catch(IOException){}catch(UnauthorizedAccessException){}catch(System.ComponentModel.Win32Exception){}
                if(!Closed&&picker==dialog){
                    picker=null;selection=number;
                    Emit(new {kind="selected",document=Document,number,token});
                }
            }
        }));
    }
    public bool Operation(string op,D req){
        D doc=(D)req["document"];
        if(Closed||secret==null||Generation!=Number(doc["generation"]))return false;
        if(op=="close"){Close();return true;}
        if(op=="cancel"){Clear();return true;}
        long number=Number(req["number"]);
        if(op=="pick"){Pick(number);return true;}
        if(op!="deliver"||core.Source!=entry)return false;
        if(req["file"]!=null&&(selection!=number||token==null||!Equals(((D)req["file"])["token"],token)))return false;
        core.PostWebMessageAsJson(Json(new {document=Document,number,text=req["text"],file=req["file"]}));
        Clear();return true;
    }
    void End(){
        if(Closed)return;
        Closed=true;Clear();secret=null;Events.Clear();
        Emit(new {kind="detached",document=Document});
    }
    public void Close(){
        End();
        if(!top.IsDisposed){top.Close();top.Dispose();}
    }
}

static class BrowserHost {
    static List<Page> pages=new List<Page>();
    static List<string> profiles=new List<string>();
    static async Task<object> Run(D req){
        string op=(string)req["op"];
        if(op=="web"&&Page.Config==null){Page.Config=req;return true;}
        if(op=="next"){
            for(int i=0;i<pages.Count;i++){
                Page p=pages[0];pages.RemoveAt(0);pages.Add(p);
                if(p.Overflow)throw new OverflowException();
                if(p.Events.Count>0){
                    object item=p.Events.Dequeue();
                    if(p.Closed)pages.Remove(p);
                    return item;
                }
            }
            return null;
        }
        long id=Page.Number(((D)req["document"])["id"]);
        Page page=pages.Find(p=>p.Id==id);
        if(op=="open"&&page==null){
            page=new Page();profiles.Add(page.Profile);
            try{await page.Open(req);}catch{page.Close();throw;}
            pages.Add(page);
            return true;
        }
        return page!=null&&page.Operation(op,req);
    }
    [STAThread] static void Main(){
        Application.EnableVisualStyles();
        var input=new StreamReader(Console.OpenStandardInput(),new UTF8Encoding(false));
        var output=new StreamWriter(Console.OpenStandardOutput(),new UTF8Encoding(false)){AutoFlush=true};
        var control=new Control();
        IntPtr ready=control.Handle;
        var thread=new Thread(()=>{
            try{
                string line;
                while((line=input.ReadLine())!=null){
                    D req=new JavaScriptSerializer().Deserialize<D>(line);
                    var completed=new TaskCompletionSource<string>();
                    control.BeginInvoke(new Action(async delegate{
                        try{object result=await Run(req);completed.SetResult(Page.Json(new {ok=result}));}
                        catch(OverflowException){completed.SetResult(Page.Json(new {error="overflow"}));}
                        catch(Exception){completed.SetResult(Page.Json(new {error=(string)req["op"]=="open"?"no_engine":"denied"}));}
                    }));
                    output.WriteLine(completed.Task.Result);
                }
            }finally{
                control.BeginInvoke(new Action(delegate{
                    foreach(Page p in pages)p.Close();
                    Application.ExitThread();
                }));
            }
        });
        thread.IsBackground=true;thread.Start();
        Application.Run();
        foreach(string path in profiles){
            for(int n=0;n<20&&Directory.Exists(path);n++){
                try{Directory.Delete(path,true);}
                catch(IOException){Thread.Sleep(25);}
                catch(UnauthorizedAccessException){Thread.Sleep(25);}
            }
        }
    }
}
