export class ComicController {
  constructor({ interval = 3, animate = async () => {}, onChange = () => {}, onNextChapter = () => {}, autoNext = true, nextChapterAvailable = false, setTimer = (...args) => globalThis.setTimeout(...args), clearTimer = (id) => globalThis.clearTimeout(id) }) {
    this.interval = Math.max(1, Math.min(6, Number(interval) || 3)); this.animate = animate; this.onChange = onChange;
    this.onNextChapter = onNextChapter; this.autoNext = !!autoNext; this.nextChapterAvailable = nextChapterAvailable === null ? null : !!nextChapterAvailable;
    this.setTimer = setTimer; this.clearTimer = clearTimer; this.timer = null; this.generation = 0;
    this.state = "PAUSED"; this.index = 0; this.count = 0; this.direction = "ltr";
    this.pauseAfterAnimation = false;
  }
  configure(count, index = 0, direction = "ltr") { this.cancel(); this.pauseAfterAnimation=false; this.count = count; this.index = Math.max(0, Math.min(count - 1, index)); this.direction = direction; this.state = "PAUSED"; this.onChange(this); }
  cancel() { this.generation++; if (this.timer !== null) this.clearTimer(this.timer); this.timer = null; }
  setInterval(seconds) { this.interval = Math.max(1, Math.min(6, Number(seconds)||3)); }
  play() { if (!this.count) return; if (this.state === "ENDED") this.index = 0; this.state = "WAITING"; this.schedule(); this.onChange(this); }
  pause() { if(this.state==="ANIMATING"||this.state==="PRELOADING"){this.pauseAfterAnimation=true;return;}this.cancel(); this.state = "PAUSED"; this.onChange(this); }
  suspend() { this.cancel();this.pauseAfterAnimation=false;this.state="PAUSED";this.onChange(this); }
  setAutoNext(enabled) {
    this.autoNext = !!enabled;
    if (!this.autoNext && this.state === "CHAPTER_END_WAITING") {
      this.cancel(); this.state = "ENDED"; this.onChange(this);
    }
  }
  setNextChapterAvailable(available) {
    this.nextChapterAvailable = available === null ? null : !!available;
    if (this.state === "CHAPTER_END_WAITING") {
      if (this.nextChapterAvailable === false) {
        this.cancel(); this.state = "ENDED";
      } else if (this.nextChapterAvailable === true && this.timer === null) {
        this.scheduleNextChapter();
      }
    }
    this.onChange(this);
  }
  schedule() { this.cancel(); const g=this.generation; this.timer=this.setTimer(()=>{this.timer=null;if(g===this.generation)return this.next(true)},this.interval*1000); }
  scheduleNextChapter() { this.cancel(); const g=this.generation; this.timer=this.setTimer(()=>{this.timer=null;if(g===this.generation)return this.onNextChapter()},this.interval*1000); }
  async next(auto = false) {
    if (this.state === "ANIMATING" || this.state === "PRELOADING" || this.index >= this.count-1) { if(this.index>=this.count-1){this.pause();this.state="ENDED";this.onChange(this)} return; }
    const wasPlaying=auto||this.state==="WAITING", gen=++this.generation; this.pauseAfterAnimation=false;if(this.timer!==null)this.clearTimer(this.timer);this.timer=null;
    this.state="PRELOADING";this.onChange(this);
    try {
      this.state="ANIMATING"; await this.animate(this.direction === "rtl" ? "right" : "left",this.index+1);
      if(gen!==this.generation)return;
      this.index++;
      const atEnd = this.index === this.count-1;
      if (this.pauseAfterAnimation) this.state="PAUSED";
      else if (atEnd && wasPlaying && this.autoNext && this.nextChapterAvailable !== false) this.state="CHAPTER_END_WAITING";
      else if (atEnd) this.state="ENDED";
      else this.state=wasPlaying?"WAITING":"PAUSED";
      this.pauseAfterAnimation=false; this.onChange(this);
      if (wasPlaying && this.state==="WAITING") this.schedule();
      else if (this.state==="CHAPTER_END_WAITING" && this.nextChapterAvailable === true) this.scheduleNextChapter();
    }
    catch { if(gen===this.generation){this.state="ERROR";this.onChange(this)} }
  }
  async previous() { if(this.index<=0||this.state==="ANIMATING"||this.state==="PRELOADING")return;const gen=++this.generation;if(this.timer!==null)this.clearTimer(this.timer);this.timer=null;this.state="ANIMATING";this.onChange(this);try{await this.animate(this.direction==="rtl"?"left":"right",this.index-1);if(gen!==this.generation)return;this.index--;this.state="PAUSED";this.onChange(this)}catch{if(gen===this.generation){this.state="ERROR";this.onChange(this)}} }
  close() { this.cancel();this.pauseAfterAnimation=false;this.state="PAUSED";this.index=0;this.count=0;this.onChange(this); }
}
