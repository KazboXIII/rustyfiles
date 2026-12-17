use super::*;

#[derive(Clone)]
struct Slider;

impl Workspace {
    pub(in crate::workspace) fn close_studio_compare(&mut self,cx:&mut Context<Self>){
        if self.studio.comparison {self.studio.comparison=false;cx.notify();}
    }
    pub(in crate::workspace) fn studio_compare(&mut self, window:&Window,p:&Palette,cx:&mut Context<Self>)->Option<AnyElement>{
        if !self.studio.comparison {return None}
        let (a,b)=self.studio.reference.as_ref()?;
        let (name,_,_)=self.studio.selected.as_ref()?;
        let selected=self.studio.picture.as_ref()?;
        if name==a {return None}
        let w=(f32::from(window.viewport_size().width)-120.).clamp(260.,1580.);
        let h=(f32::from(window.viewport_size().height)-190.).clamp(125.,940.);
        let x=w*self.studio.wipe;
        let photo=|shot:&Proof|img(shot.image.clone()).w(px(w)).h(px(h)).flex_shrink_0().object_fit(ObjectFit::Contain);
        let bar=div().id("studio-wipe").relative().w(px(w)).h(px(h)).bg(rgb(0x101114))
            .overflow_hidden().cursor_col_resize()
            .child(photo(selected))
            .child(div().absolute().left_0().top_0().w(px(x)).h_full().overflow_hidden().child(photo(b)))
            .child(div().absolute().left(px(x-1.)).top_0().h_full().w(px(2.)).bg(rgb(0xffffff)))
            .child(div().absolute().left(px(x-15.)).top(px(h/2.-15.)).w(px(30.)).h(px(30.)).rounded_full()
                .flex().items_center().justify_center().bg(rgb(0xffffff)).text_color(rgb(0x101114)).child("↔"))
            .on_drag(Slider,|_,_,_,cx|cx.new(|_|ResizeGhost))
            .on_drag_move(cx.listener(|ws,e:&DragMoveEvent<Slider>,_,cx|{
                ws.studio.wipe=(f32::from(e.event.position.x-e.bounds.left())/f32::from(e.bounds.size.width).max(1.)).clamp(0.,1.);
                cx.notify();
            }));
        let label=format!("{}    /    {}",title(a),title(name));
        Some(div().id("studio-compare-overlay").absolute().inset_0().bg(rgba(0x050509bc)).occlude().flex()
            .items_center().justify_center().on_mouse_down(MouseButton::Left,|_,_,cx|cx.stop_propagation())
            .child(v_flex().w(px(w)).rounded(px(13.)).bg(p.card_bg).shadow_lg().overflow_hidden()
                .child(h_flex().gap_2().w_full().px_3().py_2()
                    .child(div().flex_1().min_w_0().text_ellipsis().child(label))
                    .child(chip("center-wipe","50%",false,p).on_click(cx.listener(|ws,_,_,cx|{ws.studio.wipe=0.5;cx.notify()})))
                    .child(chip("close-wipe","×",false,p).on_click(cx.listener(|ws,_,_,cx|{ws.studio.comparison=false;cx.notify()}))))
                .child(bar)).into_any_element())
    }
}
