//! Packs a folder and unpacks it again, and says how long it took: `archive_speed <folder> <empty folder for the results>`.

use std::{path::PathBuf, sync::atomic::AtomicBool, time::Instant};

use monet_platform::{
    archive,
    fileops::{self, Op},
    talk::Talk,
};

fn main() {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [from, to] = &args[..] else { return eprintln!("archive_speed <folder> <empty folder for the results>") };
    let zip = to.join("speed.zip");
    let began = Instant::now();
    archive::pack(std::slice::from_ref(from), &zip, &AtomicBool::new(false)).unwrap();
    println!("packed in {:.2?}, {} bytes", began.elapsed(), std::fs::metadata(&zip).unwrap().len());
    let (send, receive) = std::sync::mpsc::channel();
    let began = Instant::now();
    let op = Op::Extract { archive: zip, items: vec![], to: to.clone(), folder: Some("speed".into()) };
    fileops::start(0, op, Talk::new(std::sync::Arc::new(|| ())), move |done| _ = send.send(done));
    println!("unpacked in {:.2?}: {:?}", began.elapsed(), receive.recv().map(|o| (o.made, o.error)));
    println!("after {:.2?}", began.elapsed());
}
