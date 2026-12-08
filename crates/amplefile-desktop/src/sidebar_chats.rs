use super::*;

impl FileManager {
    pub(super) fn sidebar_chats(&self, frame_time: std::time::Instant, cx: &Context<Self>) -> Div {
        let mut chats =
            column().relative().flex_shrink_0().child(
                row()
                    .justify_between()
                    .mx(px(9.))
                    .mt(px(20.))
                    .mb(px(5.))
                    .child(caption("Chats"))
                    .when(self.folder.is_some(), |d| {
                        d.child(button("new-chat", "New Chat", "plus", false).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.new_worker_message(w, cx)
                            }),
                        ))
                    }),
            );
        let branch_limit=if self.extras.branches.show_all {usize::MAX}else{6};
        for (i, record) in self.extras.chats.iter().take(branch_limit).enumerate() {
            let id = record.chat.id.clone();
            let folder = record.folder.clone();
            let show_turn =
                self.folder.as_ref().is_some_and(|f| f.id == folder.id) && self.chat.id == id;
            let working = show_turn && self.chat.running().is_some();
            let question = working
                && self
                    .chat
                    .turns
                    .iter()
                    .any(|r| r.interaction.is_some() && !r.status.is_terminal());
            let attention=self.extras.branches.attention(&folder.id,&id);
            let status = if question || attention==Some("Question · ") {
                "Question · "
            } else if working || attention.is_some() {
                "Working · "
            } else {
                ""
            };
            chats = chats.child(
                row()
                    .id(("global-chat", i))
                    .h(px(42.))
                    .gap(px(8.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .control_feedback()
                    .children(self.branch_toggle(&folder.id,&id,&record.chat.title,frame_time,cx))
                    .child(styled_glyph(
                        true,
                        true,
                        self.extras.styles.get(&folder.id),
                        18.,
                    ))
                    .child(
                        column()
                            .min_w_0()
                            .child(div().truncate().child(record.chat.title.clone()))
                            .child(caption(format!("{status}{}", folder.name)).truncate()),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.visit_chat(folder.clone(), id.clone(), w, cx)
                    }))
                    .context_menu({
                        let owner=cx.weak_entity();
                        let folder=record.folder.clone();let chat=record.chat.clone();
                        move|menu,w,cx|crate::chat_lifecycle::menu(menu,owner.clone(),folder.clone(),chat.clone(),w,cx)
                    }),
            );
            for branch in self.extras.branches.sidebar_rows(&record.folder.id, &record.chat.id, Some(frame_time)) {
                let child = branch.child;
                let folder = record.folder.clone();
                let id = child.chat.clone();
                let content = row().id(SharedString::from(format!("child-row-{}-{}",folder.id,id)))
                    .pl(px(12.+10.*branch.depth.min(3) as f32)).pr(px(5.)).gap(px(5.)).min_h(px(37.)).flex_shrink_0()
                    .rounded(px(5.))
                    .when(branch.interactive, |r| r.control_feedback())
                    .children(self.branch_toggle(&folder.id,&id,&child.title,frame_time,cx).map(|button| button.disabled(!branch.interactive)))
                    .child(icon("chat",14.,BLUE))
                    .child(column().min_w_0().child(div().truncate().child(child.title.clone())).child(caption(self.child_meta(child)).truncate()))
                    .when(branch.interactive, |r| r.on_click(cx.listener(move|v,_,w,cx|v.visit_chat(folder.clone(),id.clone(),w,cx))));
                chats=chats.child(if branch.fraction < 1. {
                    div().flex_shrink_0().overflow_hidden().h(px(37. * branch.fraction))
                        .child(content.relative().top(px(-7. * (1. - branch.fraction))).opacity(branch.fraction)).into_any_element()
                } else { content.into_any_element() });
            }
        }
        if self.extras.chats.len()>6 {
            chats=chats.child(Button::new("more-sidebar-chats").ghost().compact()
                .label(if self.extras.branches.show_all {"Show Less"}else{"Show All"})
                .on_click(cx.listener(|v,_,_,cx|{v.extras.branches.show_all=!v.extras.branches.show_all;cx.notify()})));
        }
        chats
    }
}
