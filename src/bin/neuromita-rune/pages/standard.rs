//! Standard settings pages; all writable controls address the existing Core owners.
use super::super::{settings_kit as sk, standard_state::Number, settings_state::Edit, state::{Page,State}, strings, theme::*};
use crate::desktop_common::{capture,runtime::Command};
use neuromita::{localization::i18n, presentation::{StandardSettingsEdit as Section,ReleaseLoadState}, settings::{AppSettings,HistoryGenerationMode}, updater::check::{NativeUpdateResult as U,NativeDownloadResult as D}};
use rune::{El,col,row};
mod reminders;
mod beats;
mod web_tools;
pub(super) mod dataset;

fn t(s:&State,id:&str,ru:&str)->String{s.t(i18n(id,ru))}
fn local(s:&State,ru:&str,en:&str)->String{if s.locale.as_str()=="ru"{ru.into()}else{en.into()}}
fn section(s:&State,key:&'static str,title:String,description:String,icon:char,open:bool,body:El)->El{sk::collapsible(s,key,title,Some(description),icon,open,body)}
fn note(s:&State,ru:&str,en:&str)->El{sk::hint(local(s,ru,en))}
fn button(s:&State,key:&str,title:String,enabled:bool,action:impl Fn(&mut State)+'static)->El{sk::button_enabled(key,title,None,false,enabled&&(s.preview||s.engine_live())).on_press(move|s:&mut State|if enabled&&(s.preview||s.engine_live()){action(s)})}
fn toggle(s:&State,key:&str,title:String,on:bool,enabled:bool,edit:Section)->El{sk::toggle_row(s,key,title,None,on,Edit::Standard(edit),enabled&&s.standard_editable())}
pub(super) fn number(s:&State,f:Number,title:String,enabled:bool)->El{
    let enabled=enabled&&s.standard_editable();
    let Some(edit)=s.standard_ui.numbers.get(&f)else{return sk::hint(s.t(strings::settings_waiting()));};
    row().w_full().min_h(40.0).gap(10.0).items_center().child(sk::ink(title.clone()).grow(1.0).wrap())
        .child(sk::spinbox(edit,f.key(),&title,enabled,move|s:&mut State|s.standard_ui.numbers.get_mut(&f).expect("fixed numeric field"),move|s:&mut State,step|s.standard_number(f,step)))
}
pub fn game(s:&State,v:&AppSettings)->El{
    let mut requests = v.game_link;
    requests.ignore_requests = !requests.ignore_requests;
    let policy = v.minigames;
    let mut games = col().w_full().gap(8.0);
    for (field,key,ru,en,value) in [
        (0,"minigames-enable","Включить игры","Enable games",policy.enabled),
        (1,"minigames-unity","Разрешить запуск игр при подключённом Unity","Allow new games while Unity is connected",policy.allow_with_unity),
        (2,"minigames-chess","Шахматы","Chess",policy.chess),
        (3,"minigames-sea","Морской бой","Sea Battle",policy.sea_battle),
    ] {
        let mut next=policy;
        match field {0=>next.enabled=!value,1=>next.allow_with_unity=!value,2=>next.chess=!value,_=>next.sea_battle=!value}
        games=games.child(toggle(s,key,local(s,ru,en),value,field==0||policy.enabled,Section::Minigames(next)));
    }
    let owner = s.selection.map(|selection| s.t(neuromita::character::character_definition(selection.character).name));
    games=games.child(note(s,"Разрешения ограничивают новые партии. Уже начатые партии можно продолжать и завершать.","Permissions restrict new matches. Existing matches can still be played or closed."))
        .child(sk::value_row(local(s,"Персонаж Sandbox","Sandbox character"),owner.unwrap_or_else(||"—".into())))
        .child(row().w_full().gap(10.0)
            .child(button(s,"game-chess-open",local(s,"Шахматы","Chess"),s.engine_live()&&s.selection.is_some(),|s|s.open_game(super::super::game_windows::Kind::Chess)))
            .child(button(s,"sea-open",local(s,"Морской бой","Sea Battle"),s.engine_live()&&s.selection.is_some(),|s|s.open_game(super::super::game_windows::Kind::SeaBattle))));
    col().w_full().gap(12.0)
        .child(section(s,"game-mod",local(s,"Настройки мода","Mod settings"),local(s,"Внутриигровые меню мода и обработка запросов из игры.","In-game menus and game request handling."),'\u{f0b0}',true,col().gap(8.0).child(sk::toggle_row(s,"game-voice",s.t(strings::settings_game_voice()),None,v.voice.in_game,Edit::VoiceInGame(!v.voice.in_game),s.standard_editable())).child(toggle(s,"game-ignore-requests",local(s,"Игнорировать запросы из игры","Ignore game requests"),v.game_link.ignore_requests,true,Section::GameLink(requests))).child(note(s,"Блокирует новые Reply, React и Initiate из GameLink. Сообщения, события, контекст и соединение сохраняются; уже принятые запросы не отменяются.","Blocks new Reply, React and Initiate from GameLink. Messages, events, context and connection remain active; admitted requests are not cancelled."))))
        .child(section(s,"game-dialogues",local(s,"Диалоги","Dialogues"),local(s,"Автоматические разговоры персонажей и продолжения.","Automatic character dialogue and continuations."),'\u{f086}',false,note(s,"Ограничения цепочек из Python ещё не перенесены в нативную политику диалогов.","Python chain limits are not yet native dialogue policy settings.")))
        .child(section(s,"game-minigames",local(s,"Игры","Games"),local(s,"Включение и выбор доступных мини-игр с Митой.","Enable and choose available minigames with Mita."),'\u{f11b}',true,games))
        .child(section(s,"game-beat",local(s,"Бит-синхронизация","Beat synchronization"),local(s,"Синхронизация покачивания головы Миты с битами музыки.","Synchronize Mita's head movement with music beats."),'\u{f001}',false,beats::view(s,&v.beats)))
}
fn tools(s:&State,v:&AppSettings)->El{
    let p=&v.tools;let mut body=col().gap(8.0);
    for (i,key,ru,en,on,available) in [(0,"models-tools-enable","Вызов инструментов","Tool calls",p.enabled,true),(1,"models-calculator","Калькулятор","Calculator",p.calculator,p.enabled),(2,"models-memory-search","Поиск воспоминаний","Memory search",p.memory_search,p.enabled),(3,"models-web-search","Поиск в интернете","Web search",p.web.search_enabled,p.enabled&&p.web.search_endpoint.is_some()),(4,"models-web-reader","Чтение страниц","Web reader",p.web.reader_enabled,p.enabled&&!p.web.reader_allowed_hosts.is_empty())]{let mut next=p.clone();match i{0=>next.enabled=!on,1=>next.calculator=!on,2=>next.memory_search=!on,3=>next.web.search_enabled=!on,_=>next.web.reader_enabled=!on};next.web.enabled=next.web.search_enabled||next.web.reader_enabled;body=body.child(toggle(s,key,local(s,ru,en),on,available,Section::Tools(next)));}
    body.child(number(s,Number::ToolDepth,local(s,"Макс. глубина цепочки тулов","Maximum tool chain depth"),p.enabled)).child(sk::value_row(local(s,"Напоминания","Reminders"),local(s,if v.reminders.enabled{"Включено"}else{"Выключено"},if v.reminders.enabled{"Enabled"}else{"Disabled"}))).child(note(s,"Поиск и чтение требуют настроенного HTTPS endpoint и списка разрешённых хостов.","Search and reading require a configured HTTPS endpoint and explicit host allowlist."))
}
fn knowledge_model(
    s: &State,
    v: &AppSettings,
    service: neuromita::ai_runtime::AiService,
    layer: &mut Vec<El>,
) -> El {
    use neuromita::ai_runtime::AiService;
    use rune_kit::{Combobox, ComboboxOption};

    let reranker = service == AiService::Reranker;
    let (key, title) = if reranker {
        ("settings-rag-reranker", "Reranker")
    } else {
        ("settings-rag-embedding", "Embedding")
    };
    let selected = v.native_knowledge.0.as_ref().and_then(|knowledge| {
        if reranker { knowledge.reranker.as_ref().map(|rank| &rank.model) } else { Some(&knowledge.embedding) }
    });
    let mut models = Vec::new();
    for package in &s.hub.packages {
        for model in &package.models {
            for receipt in model.receipts.iter().filter(|receipt| receipt.service == service && receipt.selectable) {
                let id = format!("{}:{}", receipt.reference.package_id, receipt.reference.model_id);
                if !models.iter().any(|(key, _, _)| key == &id) {
                    models.push((id, model.title.clone(), receipt.clone()));
                }
            }
        }
    }
    let current = models.iter().find(|(_, _, receipt)| Some(&receipt.reference) == selected);
    let options = models.iter().map(|(id, title, _)| ComboboxOption::new(id, title)).collect::<Vec<_>>();
    let loading = sk::worker_choices_loading(s);
    let trigger_key = format!("{key}-value-trigger");
    let trigger = if loading {
        sk::loading_field_trigger(s, &trigger_key)
    } else {
        let value = current.map(|(_, title, _)| title.clone()).unwrap_or_else(|| {
            if models.is_empty() && s.worker_catalog_error.is_some() {
                s.t(strings::settings_choices_unavailable())
            } else if let Some(selected) = selected {
                selected.model_id.clone()
            } else if models.is_empty() {
                local(s, "Нет установленных моделей", "No installed models")
            } else {
                s.t(strings::ref_voice_local_choose())
            }
        });
        sk::field_trigger(s, &trigger_key, value, None)
    };
    let combo = if reranker {
        Combobox::new(key, &s.standard_ui.reranker_combo, &options, |s: &mut State| &mut s.standard_ui.reranker_combo)
    } else {
        Combobox::new(key, &s.standard_ui.embedding_combo, &options, |s: &mut State| &mut s.standard_ui.embedding_combo)
    };
    sk::field_row(title.into(), combo
        .label(title)
        .current(current.map(|(id, _, _)| id.as_str()))
        .trigger(trigger)
        .disabled(loading || models.is_empty() || !s.standard_editable() || s.hub.busy()
            || (reranker && v.native_knowledge.0.is_none()))
        .max_height(280.0)
        .on_choose(move |s: &mut State, id, _| {
            if let Some((_, _, receipt)) = models.iter().find(|(key, _, _)| key == id) {
                s.hub_select(receipt.clone());
            }
        })
        .build(&super::super::theme::kit(), layer))
}

pub fn models(s:&State,v:&AppSettings,layer:&mut Vec<El>)->El{
    let mut dedup=v.memory;dedup.model_add_dedup_enabled=!dedup.model_add_dedup_enabled;
    let history=v.history_generation;let modes=[(HistoryGenerationMode::Off,"Off"),(HistoryGenerationMode::Keyword,"Keyword"),(HistoryGenerationMode::Fts,"FTS"),(HistoryGenerationMode::Vector,"Vector"),(HistoryGenerationMode::Fusion,"Fusion")];
    let rag=col().gap(8.0).child(sk::ink(local(s,"Режим поиска по истории","History retrieval mode"))).child(row().gap(6.0).children(modes.into_iter().map(|(mode,title)|{let mut next=history;next.mode=mode;let available=s.standard_editable()&&(!matches!(mode,HistoryGenerationMode::Vector|HistoryGenerationMode::Fusion)||v.native_knowledge.0.is_some()||mode==history.mode);sk::button_enabled(&format!("models-rag-{title}"),title.into(),None,mode==history.mode,available).on_press(move|s:&mut State|if available{s.save_standard(Section::History(next));})})))
        .child(number(s,Number::Results,local(s,"Макс. результатов RAG","Maximum RAG results"),history.mode!=HistoryGenerationMode::Off))
        .child(number(s,Number::Content,local(s,"Символов на результат","Characters per result"),history.mode!=HistoryGenerationMode::Off))
        .child(number(s,Number::Window,local(s,"Активные сообщения","Active messages"),history.mode!=HistoryGenerationMode::Off))
        .child(knowledge_model(s, v, neuromita::ai_runtime::AiService::Embedding, layer))
        .child(knowledge_model(s, v, neuromita::ai_runtime::AiService::Reranker, layer))
        .child(button(s,"models-open-hub","AI Hub".into(),true,|s|s.navigate(Page::AiHub)));
    col().w_full().gap(12.0)
        .child(section(s,"models-request",local(s,"Поведение запросов","Request behavior"),local(s,"Поведение запросов и работа инструментов. Параметры генерации — в API-пресете.","Request behavior and tools. Generation parameters belong to API presets."),'\u{f085}',true,tools(s,v)))
        .child(section(s,"models-reactions",local(s,"Настройки реакций","Reaction settings"),local(s,"Провайдеры Reply, React и Initiate назначаются персонажу.","Reply, React and Initiate providers are assigned per character."),'\u{f0e7}',false,button(s,"models-open-characters",local(s,"Настроить персонажей","Configure characters"),true,|s|s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Characters)))))
        .child(section(s,"models-memory",local(s,"Память","Memory"),local(s,"Гигиена памяти и нативные параметры добавления воспоминаний.","Memory hygiene and native memory admission settings."),'\u{f004}',true,col().gap(8.0).child(toggle(s,"models-dedup",local(s,"Дедуп при добавлении","Deduplicate on add"),v.memory.model_add_dedup_enabled,true,Section::Memory(dedup))).child(note(s,"Только воспоминания, предложенные моделью; ручной редактор не затрагивается.","Only model-proposed memories are affected; manual edits are unchanged.")).child(number(s,Number::Dedup,local(s,"Порог дедупа (0.5–1.0)","Dedup threshold (0.5–1.0)"),v.memory.model_add_dedup_enabled)).child(note(s,"TTL, фоновая ревизия и постоянная квота ещё не подключены к нативной политике.","TTL, background maintenance and persistent quotas are not yet connected to native policy."))))
        .child(section(s,"models-web",local(s,"Веб-инструменты","Web tools"),local(s,"Адрес поиска и разрешённые домены чтения.","Search endpoint and allowed reader domains."),'\u{f0ac}',false,web_tools::view(s,&v.tools)))
        .child(section(s,"models-reminders",local(s,"Напоминания","Reminders"),local(s,"Планирование и локальное время.","Scheduling and local time."),'\u{f0f3}',false,reminders::view(s,&v.reminders)))
        .child(section(s,"models-rag",local(s,"RAG и эмбеддинги","RAG and embeddings"),local(s,"Поиск по истории и подключённые семантические модели.","History retrieval and configured semantic models."),'\u{f1c0}',true,rag))
}
fn camera_selector(s:&State,v:&AppSettings,ready:bool,layer:&mut Vec<El>)->El {
    use rune_kit::{Combobox,ComboboxOption};
    let inventory=s.sandbox_ui.capture.as_ref();
    let receipt=inventory.map(|v|v.camera_inventory);
    let mut options=vec![ComboboxOption::new("none",local(s,"Не выбрана","Not selected"))];
    if let Some(view)=inventory {
        for (index,name) in view.cameras.iter().enumerate() {
            let duplicates=view.cameras.iter().filter(|n|*n==name).count();
            let title=if duplicates>1 {format!("{name} ({})",index+1)}else{name.clone()};
            options.push(ComboboxOption::new(index.to_string(),title));
        }
    }
    let selected=v.capture.camera.device_id.as_deref();
    let index=selected.and_then(|id|inventory.and_then(|view|view.camera_index(id)));
    let current=index.map(|i|i.to_string()).or_else(||selected.is_none().then(||"none".into()));
    let shown=index.and_then(|i|options.get(i+1)).map(|o|o.label.clone()).unwrap_or_else(||local(s,if selected.is_some(){"Выбранная камера недоступна"}else{"Не выбрана"},if selected.is_some(){"Selected camera unavailable"}else{"Not selected"}));
    let enabled=ready&&s.standard_editable();
    Combobox::new("capture-camera",&s.standard_ui.camera_combo,&options,|s:&mut State|&mut s.standard_ui.camera_combo)
        .current(current.as_deref()).trigger(sk::field_trigger(s,"capture-camera-value",shown,None).w_full()).width(300.0).max_height(240.0).disabled(!enabled)
        .on_choose(move|s:&mut State,id,_|{
            if !s.standard_editable(){return;}
            let Some(values)=s.settings.as_ref()else{return;};
            let mut next=values.values.capture.clone();
            next.camera.device_id=if id=="none"{None}else{
                let Some(view)=s.sandbox_ui.capture.as_ref().filter(|view|Some(view.camera_inventory)==receipt)else{return;};
                let Some(index)=id.parse::<usize>().ok()else{return;};
                let Some(device)=view.camera_ids.get(index)else{return;};
                Some(device.clone())
            };
            s.save_standard(Section::Capture(next));
        }).build(&sk::form_kit(),layer)
}
pub fn images(s:&State,v:&AppSettings,layer:&mut Vec<El>)->El{
    let cap=s.sandbox_ui.capture.as_ref();let available=cap.is_some_and(|v|v.available);let ready=s.sandbox_live()&&available&&s.sandbox_ui.media_idle()&&s.sandbox_ui.file.is_none();
    let mut next = v.capture.clone();
    let allow_game_camera = v.capture.game_camera.enabled && v.capture.game_camera.on_demand;
    next.game_camera.enabled = !allow_game_camera;
    next.game_camera.on_demand = !allow_game_camera;
    let camera=col().gap(8.0)
        .child(sk::field_row(local(s,"Камера","Camera"),camera_selector(s,v,ready,layer)))
        .child(button(s,"images-refresh-cameras",local(s,"Обновить список","Refresh list"),ready,|s|{s.standard_ui.camera_combo.close();s.capture_action(capture::Action::ListCameras)}))
        .children(cap.filter(|v|!v.status.is_empty()).map(|v|sk::hint(&v.status)));
    let game_camera=col().gap(8.0)
        .child(toggle(s,"game-camera-enable",local(s,"Разрешить снимки по запросу","Allow on-demand snapshots"),allow_game_camera,true,Section::Capture(next)))
        .child(note(s,"Приём снимка через GameLink сам по себе не запускает модель.","Receiving a snapshot via GameLink does not itself call the model."));
    col().w_full().gap(12.0)
        .child(section(s,"images-camera",local(s,"Веб-камера","Webcam"),local(s,"Устройство для ручного кадра в Песочнице.","Device for manual snapshots in Sandbox."),'\u{f030}',true,camera))
        .child(section(s,"images-mita",local(s,"Камера Миты","Mita camera"),local(s,"Игровой источник, отдельный от веб-камеры.","A game source, independent of the webcam."),'\u{f03d}',false,game_camera))
}
fn update_status(s:&State,r:&Result<U,String>)->String{match r{Ok(U::NotPublished)=>local(s,"Нативный релиз пока не опубликован.","Native release is not published."),Ok(U::UnsupportedPlatform)=>local(s,"Платформа не поддерживается.","Unsupported platform."),Ok(U::NoCompatibleArtifact{tag})=>format!("{tag}: {}",local(s,"нет подходящего файла с SHA-256","no compatible artifact with SHA-256")),Ok(U::UncomparableVersion{tag})=>format!("{tag}: {}",local(s,"версия несопоставима","version cannot be compared")),Ok(U::Current{tag})=>format!("{tag}: {}",local(s,"версия актуальна","up to date")),Ok(U::OlderPublished{tag})=>format!("{tag}: {}",local(s,"релиз старее установленного","published release is older")),Ok(U::Available{tag,asset_name})=>format!("{tag} · {asset_name}"),Err(e)=>e.clone()}}
pub fn updates(s:&State)->El{
    let u=&s.standard_ui;let busy=s.update_busy();let ready=s.engine_live()&&!busy;
    let status=if u.update_ticket.is_some(){local(s,"Подготовка проверенного пакета…","Preparing verified package…")}else if u.checking_update{local(s,"Проверка релиза…","Checking release…")}else if u.downloading_update{local(s,"Проверенное скачивание…","Downloading and verifying…")}else{u.update.as_ref().map(|r|update_status(s,r)).unwrap_or_else(||local(s,"Проверка ещё не выполнялась.","Not checked yet."))};
    let mut native=col().gap(8.0).child(sk::value_row(local(s,"Установленная версия","Installed version"),format!("v{}",neuromita::version::VERSION))).child(sk::operation_feedback("updates-check-feedback", Some((status, MUTED)))).child(row().gap(8.0).child(button(s,"updates-check",local(s,"Проверить обновления","Check for updates"),ready,|s|s.check_update())).child(button(s,"updates-download",local(s,"Скачать","Download"),ready&&matches!(u.update,Some(Ok(U::Available{..}))),|s|s.download_update())));
    native=native.child(sk::operation_feedback("updates-download-feedback", u.download.as_ref().map(|result| (match result{Ok(D::Verified{tag,asset_name,size,..})=>format!("{tag} · {asset_name} · {size} B — {}",local(s,"SHA-256 проверен; установка не выполнялась","SHA-256 verified; not installed")),Ok(D::NotEligible(r))=>update_status(s,&Ok(r.clone())),Err(e)=>e.clone()}, if result.is_err() { DANGER } else { MUTED }))));
    native=native.child(button(s,"updates-install",local(s,"Установить и перезапустить","Install and restart"),s.can_install_update()&&u.update_review.is_none(),|s|s.review_update()));
    if let Some(D::Verified{tag,asset_name,sha256,size,..})=&u.update_review {
        native=native.child(sk::hint(format!("{tag} · {asset_name} · {size} B"))).child(sk::hint(format!("SHA-256: {sha256}"))).child(note(s,"Приложение завершит работу и отдельный updater применит скачанный пакет. Сохраните незавершённые изменения. Продолжить?","The app will shut down and a separate updater will apply the downloaded package. Save unfinished changes. Continue?"))
            .child(row().gap(8.0).child(button(s,"updates-install-confirm",local(s,"Подтвердить","Confirm"),s.can_install_update(),|s|s.prepare_update())).child(button(s,"updates-install-cancel",local(s,"Отмена","Cancel"),true,|s|s.standard_ui.update_review=None)));
    }
    native=native.child(sk::operation_feedback("updates-install-feedback",
        u.update_error.as_ref().map(|error| (error.clone(), DANGER))));
    let mut releases=col().gap(8.0).child(row().gap(8.0).child(button(s,"updates-feed-refresh",local(s,"Обновить список","Refresh list"),s.engine_live()&&!matches!(s.releases.state,ReleaseLoadState::Loading),|s|{s.dispatch(Command::RefreshReleases);})).child(button(s,"updates-feed-open",local(s,"Все релизы","All releases"),true,|s|s.navigate(Page::Releases))));
    releases = releases.child(sk::operation_feedback("updates-feed-feedback",
        match &s.releases.state {
            ReleaseLoadState::Failed(error) => Some((error.to_string(), DANGER)),
            _ => None,
        }));
    for (i,r) in s.releases.records.iter().take(3).enumerate(){let url=r.url.clone();releases=releases.child(row().gap(8.0).items_center().child(sk::ink(&r.title).grow(1.0).wrap()).child(sk::hint(&r.date)).child(sk::button(&format!("updates-release-{i}"),s.t(strings::releases_open()),None,false).on_press_tx(move|_:&mut State,tx|{let _=tx.open_url(&url);})));}
    col().w_full().gap(12.0).child(section(s,"updates-native",local(s,"Обновление Rust-приложения","Rust application update"),local(s,"Нативный релиз и проверка контрольной суммы.","Native release and checksum verification."),'\u{f2f1}',true,native.child(note(s,"Установка доступна для проверенного пакета и стандартного каталога UserData рядом с приложением.","Installation requires a verified package and the standard UserData directory beside the application.")))).child(section(s,"updates-feed",local(s,"История релизов","Release history"),local(s,"Лента релизов проекта.","Project release feed."),'\u{f1da}',true,releases))
}
pub fn mcp(s:&State)->El{
    let u=&s.standard_ui.mcp;let enabled=s.standard_editable()&&!u.conflict;let title=|id,ru|t(s,id,ru);
    let mut body=col().w_full().gap(10.0);
    for (i,key,name,on) in [(0,"mcp-enable",title("settings.mcp.enable","Включить MCP"),u.enabled),(1,"mcp-write",title("settings.mcp.write","Разрешить изменение данных"),u.write),(2,"mcp-content",title("settings.mcp.content","Разрешить чтение содержимого"),u.content)]{
        body=body.child(row().w_full().min_h(30.0).items_center().child(sk::ink(name.clone()).grow(1.0).wrap()).child(sk::switch_control(key,name,on,enabled,move|s|{let u=&mut s.standard_ui.mcp;match i{0=>u.enabled=!u.enabled,1=>u.write=!u.write,_=>u.content=!u.content}})));
        if i==0{body=body.child(sk::field_row("HTTP URL".into(),sk::line_edit(&u.endpoint,"mcp-endpoint","HTTP URL","http://127.0.0.1:8766/mcp".into(),enabled,false,false,|s:&mut State|&mut s.standard_ui.mcp.endpoint)));}
    }
    if let Some(v)=&s.standard_ui.mcp_status{let endpoint=v.endpoint.clone();body=body.child(row().w_full().items_center().gap(8.0).child(sk::status_pill("mcp-status",format!("{} {}",if v.active{title("settings.mcp.active","Активен")}else{title("settings.mcp.inactive","Неактивен")},v.endpoint),if v.active{SUCCESS}else{MUTED}).grow(1.0).min_w(0.0)).child(sk::button_enabled("mcp-copy",local(s,"Копировать URL","Copy URL"),None,false,!v.endpoint.is_empty()).on_press_tx(move|_:&mut State,tx|tx.copy(endpoint.clone()))));}
    body = body.child(sk::operation_feedback("mcp-operation-feedback",
        s.standard_ui.mcp_status.as_ref().and_then(|status| status.error.as_ref())
            .map(|error| (error.to_string(), DANGER))));
    if u.conflict{body=body.child(note(s,"Настройки MCP изменены извне. Обновите черновик.","MCP settings changed externally. Reload the draft."));}
    let valid=u.value().validate().is_ok();if !valid{body=body.child(note(s,"Допустим HTTP loopback IP с явным портом и путём.","Use an HTTP loopback IP with an explicit port and path."));}
    body.child(row().gap(8.0).child(button(s,"mcp-reset",local(s,"Сбросить","Reset"),s.standard_editable()&&(u.dirty()||u.conflict),|s|if let Some(v)=&s.settings{s.standard_ui.mcp.load(&v.values.mcp)})).child(sk::button_enabled("mcp-apply",title("settings.mcp.apply","Применить"),None,true,enabled&&valid&&u.dirty()).on_press(|s:&mut State|s.save_mcp_draft())))
}
pub fn data(s:&State)->El{col().w_full().gap(12.0).child(section(s,"dataset",local(s,"Сбор данных","Data collection"),local(s,"Наборы данных для дообучения.","Datasets for fine-tuning."),'\u{f1c0}',true,dataset::view(s)))}
