
    #[test]
    fn overlay_cost() -> Result<()> {
        use std::{os::unix::fs::MetadataExt,time::Instant};
        let (dir,backend,_) = fixture()?;
        let root=dir.path();
        let size=128*BLOCK;
        let file=tempfile::tempfile_in(root)?;
        file.set_len(size as u64)?;
        backend.import("blank",&file)?;
        let mut parent=Disk::open(backend.clone(),"blank",root,true)?;
        for i in 0..128 {
            parent.write((i*BLOCK) as u64,&vec![i as u8+1;BLOCK])?;
        }
        parent.capture(root)?;
        drop(parent);
        let mut child=Disk::open(backend,"blank",root,true)?;
        let used=|d:&Disk|d.work.file.metadata().unwrap().blocks()*512;
        let t=Instant::now();
        child.inherit(root)?;
        let open=t.elapsed();
        let initial=used(&child);
        let mut buf=vec![0;BLOCK];
        let t=Instant::now();
        for i in 0..128 {
            child.read((i*BLOCK) as u64,&mut buf)?;
            assert!(buf.iter().all(|v|*v==i as u8+1));
        }
        let scan=t.elapsed();
        let read=used(&child);
        child.write(32768,b"hello")?;
        println!("cost inherit {:?} read {:?} bytes {} {} {}",open,scan,initial,read,used(&child));
        Ok(())
    }
