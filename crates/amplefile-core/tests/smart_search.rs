use amplefile_core::{ChatMessage,Registry,append_chat_message_pinned,refresh_smart_search,set_smart_search_enabled,smart_search,smart_search_status};
use std::{fs,io,path::Path,os::unix::fs::symlink};
use serde_json::Value;
#[test]
fn words_index_reads_changes_and_respects_ownership_and_live_exclusions()->io::Result<()>{
 let temp=tempfile::tempdir()?;let state=temp.path().join("state");let root=temp.path().join("folder");
 fs::create_dir(&root)?;let folder=Registry::connect(&state,&root)?;
 fs::write(root.join("notes.md"),"Earlier note\nA dog needs its rabies vaccination")?;
 fs::write(root.join("copy.md"),"Earlier note\nA dog needs its rabies vaccination")?;
 append_chat_message_pinned(&root,&folder.id,"chat-1",&ChatMessage::turn("msg-1".into(),"user","Rabies vaccination follow-up".into(),1700000000000))?;
 assert!(!smart_search_status(&state,&folder)?.enabled);
 assert!(smart_search(&state,&folder,"vaccination",10)?.hits.is_empty());
 set_smart_search_enabled(&state,&folder,true)?;
 let s=refresh_smart_search(&state,&folder)?;assert_eq!(s.files,Some(2));assert_eq!(s.chat_messages,Some(1));
 let r=smart_search(&state,&folder,"rabies vaccination",10)?;
 assert_eq!(r.hits.len(),2);
 let hit=r.hits.iter().find(|h|h.source=="file").unwrap();
 assert!(hit.fresh);assert_eq!(hit.duplicates.len(),1);assert_eq!(hit.strength,"strong");
 fs::write(root.join("copy.md"),"Different");fs::write(root.join("notes.md"),"Different")?;
 assert!(!smart_search(&state,&folder,"rabies",10)?.hits.iter().find(|h|h.source=="file").unwrap().fresh);
 refresh_smart_search(&state,&folder)?;
 assert_eq!(smart_search(&state,&folder,"rabies",10)?.hits.len(),1);
 let sub=root.join("new");fs::create_dir(&sub)?;fs::write(sub.join("private.txt"),"privatecapability")?;
 refresh_smart_search(&state,&folder)?;assert_eq!(smart_search(&state,&folder,"privatecapability",10)?.hits.len(),1);
 Registry::connect(&state,&sub)?;assert!(smart_search(&state,&folder,"privatecapability",10)?.hits.is_empty());
 fs::create_dir(root.join("ignored"))?;fs::write(root.join("ignored/a"),"hiddenreference")?;refresh_smart_search(&state,&folder)?;
 fs::write(root.join(".gitignore"),"ignored/\n")?;assert!(smart_search(&state,&folder,"hiddenreference",10)?.hits.is_empty());
 fs::rename(root.join("ignored"),root.join("moved"))?;symlink(root.join("moved"),root.join("ignored"))?;
 assert!(smart_search(&state,&folder,"hiddenreference",10)?.hits.is_empty());
 set_smart_search_enabled(&state,&folder,false)?;assert!(smart_search(&state,&folder,"rabies",10)?.hits.is_empty());Ok(())
}

/// Uses the independent built release for both FTS candidate ranking and SQLite interchange.
#[test]
#[ignore="requires released JavaScript modules and the original relevance set"]
fn release_relevance_corpus()->io::Result<()>{
 let modules=std::env::var_os("AMPLEFILE_RELEASE_LOCAL_JS").unwrap();
 let source=std::env::var_os("AMPLEFILE_RELEASE_RELEVANCE_SET").unwrap();
 let temp=tempfile::tempdir()?;let state=temp.path().join("state");let root=temp.path().join("folder");
 fs::create_dir(&root)?;let folder=Registry::connect(&state,&root)?;
 let corpus:Value=serde_json::from_slice(&fs::read(&source)?)?;
 for (path,value) in corpus["documents"].as_object().unwrap(){fs::write(root.join(path),value.as_str().unwrap())?;}
 set_smart_search_enabled(&state,&folder,true)?;
 let reference=|write:bool|->io::Result<Value>{
 let out=std::process::Command::new("node").args(["--input-type=module","-e",r#"
 import fs from 'node:fs/promises';import {pathToFileURL} from 'node:url';const [base,root,id,corpus,write]=process.argv.slice(1);
 const load=file=>import(pathToFileURL(base+'/'+file));const {recallConnectedFolder}=await load('index/recall.js');
 const {ConnectedFolderIndexService}=await load('index/indexer.js');const {noEmbedder}=await load('index/embedder.js');
 if(write==='true'){const folder={id,connectedFolderRoot:root};const index=new ConnectedFolderIndexService({embedder:noEmbedder,resolve:async()=>folder,delays:{shownMs:600000,changedMs:600000,turnMs:600000,retryMs:600000},extract:{pdf:null}});await index.configure(folder,{mode:'on'});await index.sync(folder);await index.close();}
 const queries=JSON.parse(await fs.readFile(corpus)).queries; const results=[];
 for(const {query} of queries){let r=await recallConnectedFolder(root,query,{limit:10,embedder:noEmbedder});results.push(r.hits.map(h=>h.path));}
 console.log(JSON.stringify(results));
 "#]).arg(&modules).arg(&root).arg(&folder.id).arg(&source).arg(write.to_string()).env("AMPLEFILE_STATE_DIR",&state).env("HOME",temp.path()).output()?;
 assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));Ok(serde_json::from_slice(&out.stdout)?)
 };
 let compare=|phase:&str,expected:&Value|->io::Result<()>{
 let mut top1=0;let mut exact=0;let mut answerable=0;let mut relevant3=0;let mut overlap=0;let mut total=0;
 for(q,old) in corpus["queries"].as_array().unwrap().iter().zip(expected.as_array().unwrap()){
 let hits=smart_search(&state,&folder,q["query"].as_str().unwrap(),10)?.hits.into_iter().filter_map(|h|h.path).collect::<Vec<_>>();
 let was=old.as_array().unwrap().iter().filter_map(Value::as_str).collect::<Vec<_>>();
 top1+=usize::from(hits.first().map(String::as_str)==was.first().copied());
 exact+=usize::from(hits==was);overlap+=hits.iter().filter(|s|was.contains(&s.as_str())).count();total+=was.len();
 let relevant=q["relevant"].as_array().unwrap();if !relevant.is_empty(){answerable+=1;relevant3+=usize::from(hits.iter().take(3).any(|s|relevant.iter().any(|v|v==s)));}
 }
 eprintln!("{phase}: release top-result agreement {top1}/64, identical lists {exact}/64, hit overlap {overlap}/{total}, relevant in top three {relevant3}/{answerable}");
 assert!(top1>=60 && overlap*100>=95*total);Ok(())
 };
 let from_release=reference(true)?;
 compare("release-produced index",&from_release)?;
 refresh_smart_search(&state,&folder)?;
 compare("incrementally refreshed release index",&reference(false)?)?;
 let other=temp.path().join("native");fs::create_dir(&other)?;
 let db=state.join("state/connected-folders");let dbdir=fs::read_dir(&db)?.next().unwrap()?.path().join("index");
 fs::rename(&dbdir,other.join("release-index"))?;
 refresh_smart_search(&state,&folder)?;
 compare("Rust-produced index",&reference(false)?)?;
 assert!(Path::new(&dbdir).join("index.sqlite").exists());Ok(())
}
