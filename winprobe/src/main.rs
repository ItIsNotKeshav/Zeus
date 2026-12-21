#[path = "../../src/video_send.rs"]
mod video_send;
struct L; impl log::Log for L { fn enabled(&self,_:&log::Metadata)->bool{true} fn log(&self,r:&log::Record){println!("   [{}] {}",r.level(),r.args())} fn flush(&self){} }
fn main(){
    log::set_logger(&L).unwrap(); log::set_max_level(log::LevelFilter::Info);
    let mut a=std::env::args().skip(1); let (from,to)=(a.next().unwrap(),a.next().unwrap());
    std::fs::create_dir_all(&to).unwrap();
    let mut files:Vec<_>=std::fs::read_dir(from).unwrap().map(|e|e.unwrap().path()).collect(); files.sort();
    for f in files { let name=f.file_name().unwrap().to_string_lossy().into_owned(); println!("{name}"); let t=std::time::Instant::now();
        match video_send::ready(&f,&||false){ Ok(Some(b))=>{println!("   -> video {} bytes in {:?}",b.len(),t.elapsed()); std::fs::write(format!("{to}/{name}.mp4"),b).unwrap()} Ok(None)=>println!("   -> document"), Err(e)=>println!("   -> error {e}")}
    }
    println!("left behind: {:?}", std::fs::read_dir(std::env::temp_dir()).unwrap().filter_map(|e|e.ok()).map(|e|e.file_name()).filter(|n|n.to_string_lossy().starts_with("zeus-video-")).collect::<Vec<_>>());
}
