// 仅用于测试：在普通浏览器里模拟 Tauri 的全局 API 与后端命令（行为对齐 qingdu-core）。
// 状态存在 localStorage 里，所以「刷新页面」可以模拟「退出后重新启动应用」。
(() => {
  const FIX = window.__FIXTURE; // { files: { path: text } }
  const KEY = "fake-lib";
  const blank = () => ({ books: [], texts: {}, settings: { speed: 30, fontSize: 20, underline: true, reopenLast: true, comicAutoNext: true, comicIntervalMs:3000, layoutMode: "smart", lineHeight: 2, paraGap: 0.6, indent: true, fontFamily: "song", fontCustom: "", fontBold: false, theme: "system", adFilter: true, adWords: [], adAllow: {} }, fonts: [], servers: window.__EMPTY_SERVERS__ ? [] : [{id:"test-talebook",kind:"talebook",name:"TaleBook",baseUrl:"http://localhost:8082",username:null,hasPassword:false},{id:"test-komga",kind:"komga",name:"Komga",baseUrl:"http://localhost:25600",username:null,authMode:"basic",hasPassword:false}] });
  const load = () => JSON.parse(localStorage.getItem(KEY) || "null") || blank();
  const save = (s) => localStorage.setItem(KEY, JSON.stringify(s));
  const hash = (t) => {
    let h = 2166136261;
    for (let i = 0; i < t.length; i++) h = Math.imul(h ^ t.charCodeAt(i), 16777619);
    return `local:${(h >>> 0).toString(16)}-${t.length}`;
  };
  const entry = (s, m) => ({ ...m, cached: m.id in s.texts, available: m.kind === "comic" ? !!m.path : m.id in s.texts });
  window.__talebookBooks ||= [
    {id:"101",title:"合成 EPUB",author:"作者甲",formats:["epub"],status:"readable"},
    {id:"102",title:"合成 TXT",author:"作者乙",formats:["txt"],status:"readable"},
    {id:"103",title:"合成 MOBI",author:"作者丙",formats:["mobi"],status:"convert"},
    {id:"104",title:"合成 PDF",author:"作者丁",formats:["pdf"],status:"unsupported",message:"PDF 暂不支持"},
  ];
  window.__calls = [];

  const commands = {
    get_settings: () => ({ reopenLast: true, ...load().settings }),
    save_settings: ({ settings }) => { const s = load(); s.settings = settings; save(s); return settings; },
    list_books: () => { const s = load(); return [...s.books].sort((a, b) => b.lastOpened - a.lastOpened).map((m) => entry(s, m)); },
    detect_file_kind: ({path}) => /\.(cbz|cbr|zip|rar)$/i.test(path) ? "comic" : "text",
    open_comic: ({path}) => {
      if (!path.endsWith(".cbz") && !path.endsWith(".cbr") && !path.endsWith(".zip") && !path.endsWith(".rar")) throw "不是支持的漫画压缩包";
      const s=load(),id=window.__chapterFixture?`local:${path}`:"local:synthetic-comic-001";let meta=s.books.find(b=>b.id===id);const existingHistory=!!meta;
      if(window.__chapterFixture){const name=path.split("/").pop().replace(/\.[^.]+$/,"");meta=meta||{id,name,source:"local",kind:"comic",path,encoding:"漫画压缩包",sizeBytes:512,lastOpened:Date.now(),progress:0,comic:{page:0,direction:"ltr",coverSingle:true,pageCount:3}};meta.name=name;meta.path=path;meta.lastOpened=Date.now();s.books=[...s.books.filter(b=>b.id!==id),meta];save(s);return {session:`synthetic-${name}`,existingHistory,history:entry(s,meta),book:{id,name,format:"zip",pages:[{index:0,name:"cover.jpg",width:600,height:900,broken:false},{index:1,name:"1.jpg",width:600,height:900,broken:false},{index:2,name:"2.jpg",width:600,height:900,broken:false}]}};}
      if(!meta)meta={id,name:"synthetic.cbz",source:"local",kind:"comic",path,encoding:"漫画压缩包",sizeBytes:1024,lastOpened:Date.now(),progress:0,comic:{page:0,direction:"ltr",coverSingle:true,pageCount:12}};
      meta.path=path;meta.lastOpened=Date.now();s.books=[...s.books.filter(b=>b.id!==id),meta];save(s);
      if(window.__comicLargeFixture){const pages=[{width:4000,height:5800},{width:2800,height:4059},{width:2800,height:4059},{width:2560,height:1707}];return {session:"synthetic-session",existingHistory,history:entry(s,meta),book:{id,name:meta.name,format:"zip",pages:pages.map((p,index)=>({index,name:`page-${index+1}.png`,...p,broken:false}))}};}
      return {session:"synthetic-session",existingHistory,history:entry(s,meta),book:{id,name:meta.name,format:"zip",pages:[
        {index:0,name:"00-cover.jpg",width:1200,height:800,broken:false},{index:1,name:"page/1.png",width:600,height:900,broken:false},{index:2,name:"page/2.jpg",width:600,height:900,broken:false},{index:3,name:"page/10.webp",width:600,height:900,broken:false},{index:4,name:"page/11.png",width:600,height:900,broken:false},{index:5,name:"page/12-wide.png",width:1200,height:800,broken:false},{index:6,name:"page/13-wide.png",width:1200,height:800,broken:false},{index:7,name:"page/14.png",width:600,height:900,broken:false},{index:8,name:"page/15.png",width:600,height:900,broken:true},{index:9,name:"page/16.gif",width:320,height:480,broken:false},{index:10,name:"卷1/3.png",width:600,height:900,broken:false},{index:11,name:"卷2/4.png",width:600,height:900,broken:false}
      ]}};
    },
    save_comic_progress: ({id,page,direction,coverSingle}) => {const s=load(),m=s.books.find(b=>b.id===id);if(!m)throw "没有找到这条阅读记录";m.comic={...m.comic,page,direction,coverSingle};m.progress=page/(m.comic.pageCount||1);m.lastOpened=Date.now();save(s);},
    close_comic: () => {},
    open_book_path: ({ path }) => {
      const text = FIX.files[path];
      if (text === undefined) throw "读写失败：找不到文件";
      const s = load();
      const id = hash(text);
      const old = s.books.find((b) => b.id === id);
      const meta = { id, name: path.split("/").pop(), source: "local", path, encoding: "UTF-8",
        sizeBytes: text.length * 3, lastOpened: Date.now(), progress: old?.progress ?? 0, anchor: old?.anchor ?? 0 };
      s.books = s.books.filter((b) => b.id !== id).concat(meta);
      s.texts[id] = text; save(s);
      return { book: entry(s, meta), text, lossy: false };
    },
    open_book_cached: ({ id }) => {
      const s = load(); const m = s.books.find((b) => b.id === id);
      if (!m) throw "没有找到这条阅读记录";
      if (!(id in s.texts)) throw "缓存已清理，请重新选择文件";
      m.lastOpened = Date.now(); save(s);
      return { book: entry(s, m), text: s.texts[id], lossy: false };
    },
    save_progress: ({ id, progress, anchor }) => {
      const s = load(); const m = s.books.find((b) => b.id === id);
      if (!m) throw "没有找到这条阅读记录";
      m.progress = Math.min(1, Math.max(0, progress)); m.anchor = anchor; m.lastOpened = Date.now(); save(s);
    },
    remove_book: ({ id }) => { const s = load(); s.books = s.books.filter((b) => b.id !== id); delete s.texts[id]; save(s); },
    clear_history: () => save(blank()),
    clear_text_cache: () => { const s = load(); const n = JSON.stringify(s.texts).length; s.texts = {}; save(s); return n; },
    cache_bytes: () => JSON.stringify(load().texts).length,
    list_fonts: () => load().fonts || [],
    import_font: ({ path }) => { const s = load(); const id = "0123456789abcdef"; const entry = { id, name: path.split("/").pop().split(".")[0], ext: "ttf", bytes: 8 }; s.fonts = (s.fonts || []).filter((f) => f.id !== id).concat(entry); save(s); return entry; },
    load_font: () => { if (window.__fontLoadFails) throw "字体文件损坏"; return new Uint8Array([0, 1, 0, 0, 1, 2, 3, 4]); },
    remove_font: ({ id }) => { const s = load(); s.fonts = (s.fonts || []).filter((f) => f.id !== id); if (s.settings.fontFamily === `user:${id}`) s.settings.fontFamily = "song"; save(s); },
    list_servers: () => load().servers || [],
    save_server: ({ input }) => { const s=load(); const baseUrl=input.baseUrl.trim().replace(/\/$/,""); const id=baseUrl=== "http://localhost:8082" ? "test-talebook" : baseUrl==="http://localhost:25600"?"test-komga":`${input.kind}-server-${baseUrl.length}`; const old=(s.servers||[]).find(x=>x.id===input.id); const config={id,kind:input.kind,name:input.name,baseUrl,username:input.username||null,authMode:input.authMode||"basic",hasPassword:!!input.password||!!(old?.hasPassword&&old.username===input.username)}; s.servers=[...(s.servers||[]).filter(x=>x.id!==input.id&&x.id!==id),config]; save(s); return config; },
    remove_server: ({ id }) => { const s=load(); s.servers=(s.servers||[]).filter(x=>x.id!==id); save(s); },
    test_server: ({ id }) => { const s=load(); const server=s.servers.find(x=>x.id===id); if(window.__serverTestFails) return {ok:false,message:"连不上服务器:请检查地址和端口,确认电脑和书库在同一网络"}; if(server.username&&!server.hasPassword) return {ok:false,message:"请重新输入密码"}; return server.kind==="komga"?{ok:true,message:"连接成功 · Komga v0.0-test · 合成书库 · 已登录为 合成用户(可读图)"}:{ok:true,message:server.username?"连接成功 · TaleBook v0.0-test · 12 本书 · 已登录为 合成用户":"连接成功 · TaleBook v0.0-test · 12 本书 · 游客"}; },
    komga_libraries: ({serverId}) => {window.__komgaLibraryCalls=(window.__komgaLibraryCalls||0)+1;if(window.__komgaLibraryFailures>0){window.__komgaLibraryFailures--;throw "连不上服务器:首次请求失败"}if(window.__komgaOffline)throw "连不上服务器:合成 Komga 离线";return [{id:"library-1",name:"合成漫画库"}];},
    komga_series: ({serverId,libraryId,page}) => {window.__komgaSeriesCalls=(window.__komgaSeriesCalls||0)+1;if(window.__komgaSeriesFailures>0){window.__komgaSeriesFailures--;throw "连不上服务器:系列首载失败"}if(window.__komgaOffline)throw "连不上服务器:合成 Komga 离线";if(window.__libraryPaginationFixture){const perPage=window.__libraryPaginationFixture==="scroll"?40:2;const all=Array.from({length:perPage*3},(_,i)=>({id:`series-${i+1}`,name:`合成系列 ${i+1}`,booksCount:3}));return {items:all.slice(page*perPage,(page+1)*perPage),page,totalPages:3};}return {items:page===0?[{id:"series-1",name:"合成系列",booksCount:3}]:[],page,totalPages:1};},
    komga_books: ({serverId,seriesId,page}) => {window.__komgaBooksCalls=(window.__komgaBooksCalls||0)+1;if(window.__komgaOffline)throw "连不上服务器:合成 Komga 离线";return {items:page===0?[{id:"book-1",name:"合成 Komga 漫画",number:"1",pagesCount:40,status:"READY",profile:"DIVINA"},{id:"book-pdf",name:"合成 PDF",number:"2",pagesCount:0,status:"READY",profile:"EPUB"},{id:"book-processing",name:"正在分析",number:"3",pagesCount:0,status:"PROCESSING",profile:"DIVINA"}]:[],page,totalPages:1};},
    comic_neighbor: ({path,direction}) => {window.__comicNeighborCalls=(window.__comicNeighborCalls||0)+1;if(!window.__chapterFixture)return null;const stem=path.split("/").pop().replace(/\.[^.]+$/,""),match=stem.match(/\d+/);if(!match)return null;const n=Number(match[0])+(direction==="next"?1:-1);if(n<1||n>3)return null;const nextStem=stem.replace(match[0],String(n).padStart(match[0].length,"0")),nextPath=path.replace(/[^/]+$/,`${nextStem}${path.match(/\.[^.]+$/)?.[0]||""}`);return {path:nextPath,name:nextStem};},
    komga_neighbor: ({serverId,bookId,direction}) => {window.__komgaNeighborCalls=(window.__komgaNeighborCalls||0)+1;if(!window.__chapterFixture)return null;const n=Number(bookId.replace("book-",""))+(direction==="next"?1:-1);return n<1||n>3?null:{bookId:`book-${n}`,id:`book-${n}`,name:`合成 Komga 第${n}话`,number:String(n),numberSort:String(n),pagesCount:3,status:"READY",profile:"DIVINA"};},
    komga_open: ({serverId,bookId}) => {window.__komgaOpenCalls=(window.__komgaOpenCalls||0)+1;if(window.__komgaOffline)throw "连不上服务器:合成 Komga 离线";if(window.__komgaOpenError||window.__failEpisodeOpen&&bookId==="book-2")throw window.__komgaOpenError||"合成下一话打开失败";const s=load(),id=`komga:${serverId}:${bookId}`,old=s.books.find(x=>x.id===id),existingHistory=!!old,name=window.__chapterFixture?`合成 Komga 第${bookId.replace("book-","")}话`:"合成 Komga 漫画",pageCount=window.__chapterFixture?3:40;const meta={id,name,source:"komga",remote:{serverId,bookId,format:"komga"},path:null,kind:"comic",encoding:"Komga 漫画",sizeBytes:0,lastOpened:Date.now(),progress:old?.progress||0,comic:{page:old?.comic?.page||0,direction:old?.comic?.direction||"ltr",coverSingle:old?.comic?.coverSingle??true,pageCount}};s.books=[...s.books.filter(x=>x.id!==id),meta];save(s);const dimensions=window.__comicLargeFixture?[{width:4000,height:5800},{width:2800,height:4059},{width:2800,height:4059},{width:2560,height:1707}]:null;return {session:`komga-session-${bookId}`,existingHistory,history:entry(s,meta),book:{id,name:meta.name,format:"komga",pages:Array.from({length:dimensions?4:pageCount},(_,index)=>({index,name:`${index+1}.jpg`,...(dimensions?dimensions[index]:{width:1200,height:1800}),broken:false}))}};},
    talebook_list: ({query,start}) => { window.__talebookListCalls=(window.__talebookListCalls||0)+1;if(window.__talebookListFailures>0){window.__talebookListFailures--;throw window.__talebookListFailureMessage||"连不上服务器:合成网络错误";}if(window.__talebookListError)throw window.__talebookListError;const all=window.__talebookPaginationFixture?Array.from({length:window.__talebookPaginationFixture==="scroll"?120:6},(_,i)=>({id:`t-${i+1}`,title:`合成书 ${i+1}`,author:"合成作者",formats:["epub"],status:"readable"})):window.__talebookBooks; const filtered=query?all.filter(b=>b.title.includes(query)):all; const pageSize=window.__talebookPaginationFixture?(window.__talebookPaginationFixture==="scroll"?40:2):60; const items=filtered.slice(start,start+pageSize);return {total:filtered.length,bookCount:12,books:items,nextStart:start+items.length,title:"TaleBook",version:"v0.0-test",user:null}; },
    talebook_open: ({bookId}) => { window.__talebookOpenCount=(window.__talebookOpenCount||0)+1;if(window.__remoteDownloadFails)throw "连不上服务器:合成网络错误";const b=(window.__talebookBooks||[]).find(x=>x.id===bookId)||({id:bookId,title:`合成书 ${bookId}`,author:"合成作者",formats:["epub"],status:"readable"});if(b.status==="convert"&&!window.__converted) return {kind:"needsConversion",title:b.title,sourceFormat:b.formats[0].toUpperCase()};if(b.status==="unsupported")return {kind:"unsupported",message:b.message||"暂不支持此格式"}; const s=load();const id=`talebook:default-server:${bookId}`;const text=`第一章 ${b.title}\n合成内容，用来测试 TaleBook 阅读。\n`.repeat(500);const meta={id,name:b.title,author:b.author,source:"talebook",remote:{serverId:"default-server",bookId,format:b.formats.includes("txt")?"txt":"epub"},encoding:b.formats.includes("txt")?"TXT · UTF-8":"EPUB 文字模式",sizeBytes:text.length,lastOpened:Date.now(),progress:0,anchor:0};s.books=[...s.books.filter(x=>x.id!==id),meta];s.texts[id]=text;save(s);return {kind:"opened",opened:{book:entry(s,meta),text,lossy:false}}; },
    talebook_convert: () => { window.__convertCount=(window.__convertCount||0)+1;window.__pollCount=0;window.__talebookOpenCount=0;window.__pollMaxActive=0;return {status:"converting"}; },
    talebook_poll_epub: async () => { window.__pollCount=(window.__pollCount||0)+1;window.__pollActive=(window.__pollActive||0)+1;window.__pollMaxActive=Math.max(window.__pollMaxActive,window.__pollActive);try{if(window.__pollDelayMs)await new Promise(resolve=>setTimeout(resolve,window.__pollDelayMs));if(window.__pollFails)throw "synthetic network error";if(window.__pollReadyAfter!==undefined&&window.__pollCount>=window.__pollReadyAfter){window.__converted=true;const b=(window.__talebookBooks||[]).find(x=>x.id==="103");if(b)b.status="readable";return true;}return !!window.__converted;}finally{window.__pollActive--; } },
  };

  let fullscreen = false;
  window.__QINGDU_FAKE_TAURI__ = { comicImage: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/0WQAAAAASUVORK5CYII=", comicImagesByIndex: window.__COMIC_IMAGE_FIXTURES || {} };
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args) => {
        window.__calls.push(cmd);
        if (!(cmd in commands)) throw `未知命令 ${cmd}`;
        return commands[cmd](args || {});
      },
    },
    dialog: {
      open: async () => window.__nextPick ?? null,
      confirm: async () => window.__confirmAnswer !== false,
    },
    window: { getCurrentWindow: () => ({ isFullscreen: async () => fullscreen, setFullscreen: async (v) => { fullscreen = v; }, setTheme: async (v) => { window.__windowTheme = v; }, onCloseRequested: async () => () => {} }) },
    webview: { getCurrentWebview: () => ({ onDragDropEvent: async (cb) => { window.__dropCb = cb; return () => {}; } }) },
  };
  window.FontFace = class { constructor(family, source) { this.family = family; this.source = source; } async load() { if (window.__fontLoadFails) throw Error("synthetic font load failure"); return this; } };
  document.fonts.add = () => {};
  document.fonts.delete = () => true;
})();
