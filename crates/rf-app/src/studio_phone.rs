//! The Studio sender only listens for LocalSend announcements while this panel
//! is looking for a device. The offer always uses the files shown at Send time.
use super::*;
use rf_nearby::localsend::{self, Phone, Sender, Transfer};
use std::sync::atomic::Ordering;
use crate::prompt::{Button, Kind};

#[derive(Default)]
pub(super) struct PhonePanel {
    phones: Vec<Phone>,
    selected: Option<Phone>,
    listening: bool,
    checking: bool,
    progress: Option<Arc<Transfer>>,
    sending: Vec<PathBuf>,
    status: String,
    pin: bool,
    error: bool,
    last: Option<String>,
}

impl PhonePanel {
    pub(super) fn busy(&self) -> bool { self.progress.is_some() }
}

impl Drop for PhonePanel {
    fn drop(&mut self) {
        if let Some(run) = self.progress.as_ref() {run.stop()}
    }
}

fn state_dir() -> Result<PathBuf,String> {
    crate::settings::app_dir().ok_or_else(||t!("Ayar klasörü bulunamadı").into())
}

fn remembered() -> Option<Phone> {
    let bytes = std::fs::read(state_dir().ok()?.join("phone/last.json")).ok()?;
    let p:Phone=serde_json::from_slice(&bytes).ok()?;
    if p.fingerprint.len()!=64 || !p.fingerprint.bytes().all(|c|c.is_ascii_hexdigit()) {return None}
    localsend::address(&p.addr.to_string()).ok()?;
    Some(p)
}

impl Workspace {
    pub(in crate::workspace) fn show_phone(&mut self, cx:&mut Context<Self>) {
        self.preview_open=true;
        self.studio.panel=5;
        self.studio.comparison=false;
        self.studio.note.clear();
        if self.studio.phone.progress.is_none() && !self.studio.phone.listening {
            self.find_phones(cx);
        }
        cx.notify();
    }

    fn find_phones(&mut self, cx:&mut Context<Self>) {
        let panel=&mut self.studio.phone;
        if panel.listening || panel.checking || panel.progress.is_some() {return}
        panel.listening=true;
        panel.phones.clear();
        let (tx,rx)=crossbeam_channel::unbounded();
        cx.background_executor().spawn(async move {
            if let Some(p)=remembered() {let _=tx.send((p,true));}
            let _=localsend::listen(|p|tx.send((p,false)).is_ok());
        }).detach();
        cx.spawn(async move |me,cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                let keep=me.update(cx,|ws,cx| {
                    let panel=&mut ws.studio.phone;
                    loop {
                        match rx.try_recv() {
                            Ok((p,saved))=>{
                                if saved {
                                    panel.last=Some(p.fingerprint.clone());
                                    if panel.selected.is_none() && !panel.checking {panel.selected=Some(p.clone())}
                                }
                                if let Some(old)=panel.phones.iter_mut().find(|d|d.fingerprint==p.fingerprint) {
                                    *old=p.clone();
                                } else {panel.phones.push(p.clone())}
                                if panel.selected.as_ref().is_some_and(|d|d.fingerprint==p.fingerprint) && panel.progress.is_none() {
                                    panel.selected=Some(p);
                                }
                                cx.notify();
                            }
                            Err(crossbeam_channel::TryRecvError::Empty)=>return true,
                            Err(crossbeam_channel::TryRecvError::Disconnected)=>{
                                panel.listening=false;
                                cx.notify();
                                return false
                            }
                        }
                    }
                }).unwrap_or(false);
                if !keep {break}
            }
        }).detach();
        cx.notify();
    }

    fn phone_address(&mut self,window:&mut Window,cx:&mut Context<Self>) {
        let me=cx.entity().downgrade();
        let initial=self.studio.phone.selected.as_ref().map(|d|d.addr.ip().to_string()).unwrap_or_default();
        crate::prompt::show(t!("Telefon adresi"), Some(t!("LocalSend'de gösterilen yerel IPv4 adresini girin.").to_string()),
            Some((initial,"192.168.1.42".into())),vec![
                Button::new(t!("Bağlan"),Kind::Primary,move|text,_,cx|{
                    let addr=localsend::address(&text.unwrap_or_default()).map_err(|e|e.to_string())?;
                    let _=me.update(cx,|ws,cx|{
                        let panel=&mut ws.studio.phone;
                        if panel.checking || panel.progress.is_some(){return}
                        panel.checking=true;
                        panel.status.clear();
                        panel.selected=None;
                        panel.pin=false;
                        panel.error=false;
                        cx.notify();
                        cx.spawn(async move|me,cx|{
                            let result=cx.background_executor().spawn(async move{
                                let dir=state_dir()?;
                                Sender::open(&dir).and_then(|s|s.probe(addr,None)).map_err(|e|e.to_string())
                            }).await;
                            let _=me.update(cx,|ws,cx|{
                                let panel=&mut ws.studio.phone;
                                panel.checking=false;
                                match result {
                                    Ok(p)=>{
                                        panel.phones.retain(|d| d.addr!=p.addr && d.fingerprint!=p.fingerprint);
                                        panel.phones.insert(0,p.clone());
                                        panel.selected=Some(p);
                                    }
                                    Err(e)=>{panel.error=true; panel.status=e;}
                                }
                                cx.notify();
                            });
                        }).detach();
                    });
                    Ok(())
                }),Button::cancel()],window,cx);
    }

    fn phone_offer(&mut self,peer:Phone,files:Vec<PathBuf>,window:&mut Window,cx:&mut Context<Self>) {
        if self.studio.phone.pin {
            let me=cx.entity().downgrade();
            crate::prompt::show(t!("LocalSend PIN kodu"),Some(peer.name.clone()),Some((String::new(),"PIN".into())),vec![
                Button::new(t!("Gönder"),Kind::Primary,move|text,_,cx|{
                    let code=text.unwrap_or_default();
                    if code.is_empty() || code.len()>32 || !code.bytes().all(|c|c.is_ascii_digit()){
                        return Err(t!("Geçersiz PIN").into())
                    }
                    let _=me.update(cx,|ws,cx|ws.send_phone(peer.clone(),files.clone(),Some(code),cx));
                    Ok(())
                }),Button::cancel()],window,cx);
        } else {self.send_phone(peer,files,None,cx)}
    }

    fn send_phone(&mut self,peer:Phone,files:Vec<PathBuf>,pin:Option<String>,cx:&mut Context<Self>) {
        let panel=&mut self.studio.phone;
        if panel.progress.is_some() || panel.checking || files.is_empty(){return}
        let run=Arc::new(Transfer::default());
        panel.progress=Some(run.clone());
        panel.sending=files.clone();
        panel.status.clear();
        panel.error=false;
        panel.pin=false;
        let total=files.len();
        cx.notify();
        let (done,rx)=crossbeam_channel::bounded(1);
        cx.background_executor().spawn(async move {
            let outcome=(||{
                let dir=state_dir().map_err(|e|(false,e))?;
                let sender=Sender::open(&dir).map_err(|e|(false,e.to_string()))?;
                let count=sender.send(&peer,&files,pin.as_deref(),&run)
                    .map_err(|e|(e.is::<localsend::PinRequired>(),e.to_string()))?;
                let saved=serde_json::to_vec(&peer).ok()
                    .is_some_and(|b|std::fs::write(dir.join("phone/last.json"),b).is_ok());
                Ok((count,saved))
            })();
            let _=done.send(outcome);
        }).detach();
        cx.spawn(async move|me,cx|{
            loop {
                cx.background_executor().timer(Duration::from_millis(180)).await;
                let keep=me.update(cx,|ws,cx|{
                    let p=&mut ws.studio.phone;
                    cx.notify();
                    let result=match rx.try_recv() {
                        Ok(result)=>result,
                        Err(crossbeam_channel::TryRecvError::Empty)=>return true,
                        Err(_)=>Err((false,t!("Gönderim başarısız").into())),
                    };
                    p.sending.clear();
                    let cancelled=p.progress.take().is_some_and(|r|r.stopped());
                    match result {
                        Ok((count,saved))=>{
                            if saved {p.last=p.selected.as_ref().map(|d|d.fingerprint.clone())}
                            p.status=format!("{}  {count} / {total}",t!("Gönderildi"));
                        }
                        Err(_) if cancelled=>p.status=t!("İptal edildi").into(),
                        Err((pin,e))=>{p.pin=pin; p.error=true; p.status=e;}
                    }
                    false
                }).unwrap_or(false);
                if !keep {break}
            }
        }).detach();
    }

    pub(super) fn phone_view(&self,selection:Vec<PathBuf>,p:&Palette,cx:&mut Context<Self>)->AnyElement {
        let panel=&self.studio.phone;
        let files=if panel.progress.is_some(){&panel.sending}else{&selection};
        let mut view=v_flex().w_full().gap_2().child(hint(t!("Telefonda LocalSend'i aynı ağda açın. Fotoğraflar için Galeriye kaydet seçeneğini açın."),p));
        let mut list=v_flex().w_full().gap_1().py_2().px_2().rounded(px(8.)).bg(p.tile_bg)
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(format!("{}  ·  {}",t!("Seçilen dosyalar"),files.len())));
        if files.is_empty(){list=list.child(hint(t!("Önce dosya seçin"),p))}
        for file in files.iter().take(4){
            list=list.child(hint(title(file),p).w_full().text_ellipsis());
        }
        if files.len()>4 {list=list.child(hint(format!("+ {}",files.len()-4),p))}
        view=view.child(list);
        if let Some(peer)=panel.selected.as_ref() {
            let known=panel.last.as_ref()==Some(&peer.fingerprint);
            view=view.child(v_flex().gap_1().rounded(px(8.)).bg(p.selection).px_2().py_2()
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(p.accent).text_ellipsis().child(peer.name.clone()))
                .child(hint(peer.addr.to_string(),p))
                .child(hint(format!("{}  ·  {}",if known{t!("Son telefon")}else{t!("Cihazı doğrulayın")},peer.fingerprint.chars().take(12).collect::<String>()),p)));
        }
        if let Some(run)=panel.progress.as_ref() {
            let sent=run.bytes.load(Ordering::Relaxed);
            let total=run.total.load(Ordering::Acquire);
            let fraction=sent as f32 / total.max(1) as f32;
            let label=if run.stopped(){t!("Durduruluyor…").to_string()}else if sent==0{t!("Telefonda kabul edin").to_string()}
                else{format!("{} / {}",format::size(sent),format::size(total))};
            view=view.child(hint(label,p))
                .child(div().h(px(4.)).w_full().bg(p.tile_bg).rounded(px(2.)).child(div().h_full().w(relative(fraction.min(1.))).bg(p.accent)))
                .child(chip("phone-cancel",t!("İptal"),false,p).on_click(cx.listener(|ws,_,_,cx|{
                    if let Some(r)=&ws.studio.phone.progress {r.stop()}
                    cx.notify()
                })));
            return view.into_any_element()
        }
        if !panel.status.is_empty() {
            view=view.child(hint(panel.status.clone(),p).text_color(if panel.error{p.danger}else{p.accent}));
        }
        if panel.checking {return view.child(hint(t!("Bağlanıyor…"),p)).into_any_element()}
        if let Some(peer)=panel.selected.clone() && !selection.is_empty() {
            let label=if panel.pin{t!("PIN girin")}else{t!("Dosyaları gönder")};
            view=view.child(chip("phone-send",label,true,p).h(px(34.)).bg(p.accent).text_color(p.content_bg)
                .on_click(cx.listener(move |ws,_,w,cx|ws.phone_offer(peer.clone(),selection.clone(),w,cx))));
        }
        view=view.child(h_flex().gap_1()
            .child(chip("phone-ip",t!("IP adresi gir"),false,p).on_click(cx.listener(|ws,_,w,cx|ws.phone_address(w,cx))))
            .child(chip("phone-find",if panel.listening{t!("Aranıyor…")}else{t!("Yenile")},false,p)
                .on_click(cx.listener(|ws,_,_,cx|ws.find_phones(cx)))));
        for (ix,device) in panel.phones.iter().enumerate(){
            if panel.selected.as_ref().is_some_and(|d|d.fingerprint==device.fingerprint){continue}
            let peer=device.clone();
            view=view.child(line(("phone-device",ix),format!("{}  ·  {}",peer.name,peer.addr.ip()),p)
                .on_click(cx.listener(move|ws,_,_,cx|{
                    let panel=&mut ws.studio.phone;
                    panel.selected=Some(peer.clone());
                    panel.error=false;
                    panel.pin=false;
                    panel.status.clear();
                    cx.notify();
                })));
        }
        if panel.phones.is_empty() && panel.selected.is_none(){
            view=view.child(hint(t!("Telefon görünmüyorsa LocalSend'i yenileyin veya IP adresini girin."),p));
        }
        view.into_any_element()
    }
}
