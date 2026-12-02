// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Device-profile RSS favorites and account-specific Music Assistant favorites.
use crate::ha::{music::{Account, Item, youtube_show}, podcast::{show_id, MAX_DIRECT_FEEDS, MAX_FAVORITES}};
use std::{fs, io::Write, path::{Path,PathBuf}};
use serde::{Serialize,Deserialize};
#[derive(Default,Serialize,Deserialize)]
#[serde(default)]
struct Saved {
    version:u8,
    rows:Vec<Item>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    sources: Vec<Item>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    youtube: Vec<YoutubeFavorites>,
}
#[derive(Clone, Serialize, Deserialize)]
struct YoutubeFavorites { account: Account, rows: Vec<Item> }
const MAX_ACCOUNTS: usize = 16;

#[derive(Default)]
pub struct Library { path:Option<PathBuf>, rows:Vec<Item>, sources:Vec<Item>, youtube:Vec<YoutubeFavorites>, account:Option<Account>, load_error:bool }
fn valid(item:&Item)->bool {
    item.kind == "podcast" && (show_id(&item.uri).is_some() || youtube_show(&item.uri))
        && item.name.chars().count() <= 256 && item.metadata.description.chars().count() <= 2400
}
fn direct(item: &Item) -> bool { item.uri.starts_with("podcast://rss:") }
impl Library {
    pub fn load(state:&Path)->Self {
        let path=state.join("podcast-favorites.json");
        let parsed=fs::metadata(&path).ok().filter(|m|m.len()<=8<<20).and_then(|_|fs::read(&path).ok()).and_then(|v|serde_json::from_slice::<Saved>(&v).ok());
        let load_error=path.exists() && parsed.as_ref().is_none_or(|v|v.version!=1);
        let mut saved=parsed.unwrap_or_default();
        let mut rows=Vec::<Item>::new();
        let mut sources = Vec::<Item>::new();
        if saved.version == 1 {
            for source in saved.sources.into_iter().filter(|item| direct(item) && valid(item)).take(MAX_DIRECT_FEEDS) {
                if !sources.iter().any(|item| item.uri == source.uri) { sources.push(source); }
            }
            for row in saved.rows.into_iter().filter(|item| valid(item) && show_id(&item.uri).is_some()).take(MAX_FAVORITES) {
                if !rows.iter().any(|item| item.uri == row.uri)
                    && (!direct(&row) || rows.iter().filter(|item| direct(item)).count() < MAX_DIRECT_FEEDS) {
                    rows.push(row);
                }
            }
        }
        saved.youtube.truncate(MAX_ACCOUNTS);
        for group in &mut saved.youtube {
            let mut seen = std::collections::HashSet::new();
            group.rows.retain(|row| valid(row) && youtube_show(&row.uri) && seen.insert(row.uri.clone()));
            group.rows.truncate(MAX_FAVORITES);
        }
        Self {path:Some(path),rows,sources,youtube:saved.youtube,account:None,load_error}
    }
    pub fn available(&self)->bool {!self.load_error}
    pub fn rows(&self)->&[Item] {&self.rows}
    pub fn sources(&self) -> &[Item] { &self.sources }
    pub fn set_account(&mut self, account: Option<Account>) -> bool {
        if self.account == account { return false; }
        self.account = account;
        true
    }
    pub fn account(&self) -> Option<&Account> { self.account.as_ref() }
    pub fn youtube_rows(&self) -> &[Item] {
        self.youtube.iter().find(|group| Some(&group.account) == self.account.as_ref())
            .map_or(&[], |group| group.rows.as_slice())
    }
    pub fn favorites(&self) -> impl Iterator<Item = &Item> {
        self.rows.iter().chain(self.youtube_rows())
    }
    pub fn contains(&self,uri:&str)->bool {self.favorites().any(|r|r.uri==uri)}
    fn save(&self)->Result<(),()> {
        let Some(path)=&self.path else {return Ok(());};
        let data=serde_json::to_vec(&Saved {version:1,rows:self.rows.clone(),sources:self.sources.clone(),youtube:self.youtube.clone()}).map_err(|_|())?;
        if data.len()>8<<20 {return Err(());}
        let temporary=path.with_extension(format!("tmp-{}",std::process::id()));
        #[cfg(unix)] use std::os::unix::fs::OpenOptionsExt;
        let mut options=fs::OpenOptions::new();options.create(true).write(true).truncate(true);
        #[cfg(unix)] options.mode(0o600);
        let mut file=options.open(&temporary).map_err(|_|())?;
        file.write_all(&data).and_then(|_|file.sync_all()).map_err(|_|())?;
        fs::rename(&temporary,path).map_err(|_|())
    }
    pub fn toggle(&mut self,item:Item)->Result<(),()> {
        if self.load_error || !valid(&item) {return Err(());}
        if youtube_show(&item.uri) { return self.toggle_youtube(item); }
        let old=self.rows.clone();
        if let Some(i) = self.rows.iter().position(|row| row.uri == item.uri) {
            self.rows.remove(i);
        } else {
            if !self.has_favorite_room(direct(&item)) { return Err(()); }
            self.rows.push(item);
        }
        if self.save().is_err() {self.rows=old;return Err(());} Ok(())
    }
    fn toggle_youtube(&mut self, item: Item) -> Result<(), ()> {
        let account = self.account.clone().ok_or(())?;
        let old = self.youtube.clone();
        if let Some(position) = self.youtube.iter().position(|group| group.account == account) {
            let rows = &mut self.youtube[position].rows;
            if let Some(index) = rows.iter().position(|row| row.uri == item.uri) {
                rows.remove(index);
                if rows.is_empty() { self.youtube.remove(position); }
            } else if rows.len() < MAX_FAVORITES {
                rows.push(item);
            } else {
                return Err(());
            }
        } else if self.youtube.len() < MAX_ACCOUNTS {
            self.youtube.push(YoutubeFavorites { account, rows: vec![item] });
        } else {
            return Err(());
        }
        if self.save().is_err() { self.youtube = old; return Err(()); }
        Ok(())
    }
    pub fn add_source(&mut self, item: Item) -> Result<(), &'static str> {
        if self.load_error || self.path.is_none() { return Err("storage"); }
        if !direct(&item) || !valid(&item) { return Err("invalid"); }
        if self.sources.iter().any(|source| source.uri == item.uri) { return Err("duplicate"); }
        if self.sources.len() >= MAX_DIRECT_FEEDS { return Err("limit"); }
        let favorite = self.has_favorite_room(true) && !self.contains(&item.uri);
        if favorite { self.rows.push(item.clone()); }
        self.sources.push(item);
        if self.save().is_err() {
            self.sources.pop();
            if favorite { self.rows.pop(); }
            return Err("storage");
        }
        Ok(())
    }
    fn has_favorite_room(&self, direct_feed: bool) -> bool {
        self.rows.len() < MAX_FAVORITES
            && (!direct_feed || self.rows.iter().filter(|item| direct(item)).count() < MAX_DIRECT_FEEDS)
    }
    pub fn remove_source(&mut self, index: usize) -> Result<(), &'static str> {
        if self.load_error || index >= self.sources.len() { return Err("storage"); }
        let source = self.sources.remove(index);
        let favorite = self.rows.iter().position(|item| item.uri == source.uri)
            .map(|position| (position, self.rows.remove(position)));
        if self.save().is_err() {
            self.sources.insert(index, source);
            if let Some((position, item)) = favorite { self.rows.insert(position, item); }
            return Err("storage");
        }
        Ok(())
    }
    pub fn refresh(&mut self,items:&[Item]) {
        let mut changed=false;
        let youtube = self.youtube.iter_mut().find(|group| Some(&group.account) == self.account.as_ref())
            .map_or(&mut [][..], |group| group.rows.as_mut_slice());
        for old in self.rows.iter_mut().chain(youtube) {
            if let Some(new)=items.iter().find(|i|i.uri==old.uri && valid(i)) {
                // A brief outage may prevent enriching search results.
                if youtube_show(&old.uri) && new.metadata == Default::default() { continue; }
                if old!=new {*old=new.clone();changed=true;}
            }
        }
        if changed {let _=self.save();}
    }
}

// Decode only small local cached JPEG/PNG files; never fetch an image on the UI thread.
pub fn cover(path:&str)->slint::Image {
    use std::{cell::RefCell,collections::VecDeque};
    thread_local! {static IMAGES:RefCell<VecDeque<(String,slint::Image)>>=const {RefCell::new(VecDeque::new())};}
    IMAGES.with(|cache| {
        if let Some((_,image))=cache.borrow().iter().find(|(key,_)|key==path) {return image.clone();}
        let p=Path::new(path);
        let root=std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(||std::env::var_os("HOME").map(|h|PathBuf::from(h).join(".cache")));
        let Some(root)=root else {return slint::Image::default();};
        let allowed=root.join(format!("alfred-podcasts-{}",unsafe {libc::getuid()})).join("artwork");
        if p.parent()!=Some(allowed.as_path()) || p.file_stem().and_then(|v|v.to_str()).is_none_or(|v|v.len()!=64 || !v.bytes().all(|b|b.is_ascii_hexdigit())) || fs::metadata(p).map_or(true,|m|!m.is_file() || m.len()>256<<10) {return slint::Image::default();}
        let decoded=(|| {
            let mut reader=image::ImageReader::open(p).ok()?.with_guessed_format().ok()?;
            let mut limits=image::Limits::default();limits.max_image_width=Some(1024);limits.max_image_height=Some(1024);limits.max_alloc=Some(8<<20);reader.limits(limits);
            let pixels=reader.decode().ok()?.thumbnail(128,128).to_rgba8();
            let buffer=slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(pixels.as_raw(),pixels.width(),pixels.height());
            Some(slint::Image::from_rgba8(buffer))
        })();
        let Some(image)=decoded else {return slint::Image::default();};
        let mut cache=cache.borrow_mut();cache.push_front((path.to_string(),image.clone()));while cache.len()>24 {cache.pop_back();}image
    })
}
#[cfg(test)]
mod tests {
 use super::*;
 fn item(id:&str)->Item {Item {uri:format!("podcast://itunes/{id}"),name:format!("Synthetic {id}"),kind:"podcast".into(),..Default::default()}}
 #[test] fn all_favorites_survive_restart_and_are_isolated_by_profile() {
  let root=std::env::temp_dir().join(format!("podcast-library-{}",std::process::id()));let a=root.join("profile-a");let b=root.join("profile-b");fs::create_dir_all(&a).unwrap();fs::create_dir_all(&b).unwrap();
  let mut library=Library::load(&a);for n in 100..119 {library.toggle(item(&n.to_string())).unwrap();}
  assert_eq!(Library::load(&a).rows().len(),19);assert!(Library::load(&b).rows().is_empty());
  library.toggle(item("108")).unwrap();assert!(!Library::load(&a).contains("podcast://itunes/108"));assert_eq!(Library::load(&a).rows().len(),18);
  let mut updated=item("100");updated.metadata.published="2026-11-17".into();library.refresh(&[updated]);assert_eq!(Library::load(&a).rows()[0].metadata.published,"2026-11-17");fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn youtube_favorites_survive_restart_only_for_the_selected_server_and_account() {
     let dir = std::env::temp_dir().join(format!("youtube-favorites-{}", std::process::id()));
     fs::create_dir_all(&dir).unwrap();
     let account = |server: &str, user: &str| Account {
         home_assistant: format!("https://{server}.example"), entry:"entry-46".into(), user:user.into(),
     };
     let first = account("ridge", "user-a");
     let second = account("ridge", "user-b");
     let other = account("quay", "user-a");
     let show = Item {
         uri:"ytmusic_free--synthetic://podcast/channel-27".into(),
         name:"Mountain dispatch".into(), kind:"podcast".into(),
         metadata:crate::ha::podcast::Metadata { publisher:"Airfield studio".into(), ..Default::default() },
         ..Default::default()
     };
     let mut library = Library::load(&dir);
     library.toggle(item("1867")).unwrap();
     assert!(library.toggle(show.clone()).is_err());
     library.set_account(Some(first.clone()));
     library.toggle(show.clone()).unwrap();
     let mut restarted = Library::load(&dir);
     for account in [None, Some(second), Some(other)] {
         restarted.set_account(account);
         assert!(!restarted.contains(&show.uri));
         assert_eq!(restarted.favorites().count(), 1);
     }
     restarted.set_account(Some(first.clone()));
     assert_eq!(restarted.favorites().last(), Some(&show));
     restarted.toggle(show.clone()).unwrap();
     let mut again = Library::load(&dir);
     again.set_account(Some(first));
     assert!(!again.contains(&show.uri));
     fs::remove_dir_all(dir).unwrap();
 }
 #[test] fn corrupt_favorites_are_not_silently_overwritten() {
  let root=std::env::temp_dir().join(format!("podcast-corrupt-{}",std::process::id()));fs::create_dir_all(&root).unwrap();fs::write(root.join("podcast-favorites.json"),b"invalid json").unwrap();
  let mut lib=Library::load(&root);assert!(!lib.available());assert!(lib.toggle(item("345")).is_err());assert_eq!(fs::read(root.join("podcast-favorites.json")).unwrap(),b"invalid json");fs::remove_dir_all(root).unwrap();
 }
 #[test] fn failure_does_not_pretend_the_favorite_was_saved() {let mut lib=Library::load(Path::new("/nonexistent-profile-folder/no-state"));assert!(lib.toggle(item("145")).is_err());assert!(lib.rows().is_empty());assert!(lib.toggle(Item {uri:"file:///tmp/private".into(),..Default::default()}).is_err());}
 #[test]
 fn manual_sources_survive_restart_and_are_isolated_by_profile() {
     let root = std::env::temp_dir().join(format!("podcast-sources-{}", std::process::id()));
     let first = root.join("first");
     let second = root.join("second");
     fs::create_dir_all(&first).unwrap();
     fs::create_dir_all(&second).unwrap();
     let source = |name: &str, uri: &str| Item {
         name: name.into(), uri: format!("podcast://rss:{uri}"), kind: "podcast".into(), ..Default::default()
     };
     let audio = source("Tern Dispatch", "https://tern.example/programme?channel=764");
     let video = source("Fog Atlas", "https://atlas.example/recordings.xml");
     let mut a = Library::load(&first);
     let mut b = Library::load(&second);
     a.toggle(item("5429")).unwrap();
     a.add_source(audio.clone()).unwrap();
     b.add_source(video.clone()).unwrap();
     assert_eq!(a.add_source(audio.clone()), Err("duplicate"));
     let mut a = Library::load(&first);
     assert_eq!(a.sources(), &[audio.clone()]);
     assert_eq!(Library::load(&second).sources(), &[video.clone()]);
     a.toggle(audio.clone()).unwrap();
     assert_eq!(Library::load(&first).sources(), &[audio]);
     b.remove_source(0).unwrap();
     assert!(Library::load(&second).sources().is_empty());
     assert!(!Library::load(&second).contains(&video.uri));
     assert!(Library::load(&first).contains("podcast://itunes/5429"));
     fs::remove_dir_all(root).unwrap();
 }
}
