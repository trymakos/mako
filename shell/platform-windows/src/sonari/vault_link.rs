//! One short-lived, local pipe per user action. The navigation IPC only gets a nonce.
//! Both ends check the OS-reported process, Windows logon and sibling executable.
use std::fs::File;
#[cfg(test)] use std::{fs::OpenOptions,os::windows::fs::OpenOptionsExt};
use std::os::windows::{io::{AsRawHandle,FromRawHandle,OwnedHandle}};
use std::io::{Read,Write};
use std::time::{Instant,Duration};
use serde::{Deserialize,Serialize};
use windows_sys::Win32::{Foundation::*,Security::*,Storage::FileSystem::*,System::{Pipes::*,Threading::*}};
use zeroize::{Zeroize,Zeroizing};

#[derive(Serialize,Deserialize)]
pub struct Row {pub site:String,pub user:String,pub password:String}
impl Drop for Row {
 fn drop(&mut self){self.password.zeroize();self.user.zeroize();}
}
#[derive(Serialize,Deserialize)]
pub enum Request { Save(Row), Import(Vec<Row>), Fill(String,String) }
#[derive(Serialize,Deserialize)]
pub enum Reply { Saved, Imported(usize,usize), Filled(Row), Missing, Cancelled, Failed }

const LIMIT:usize=16*1024*1024;
fn name(token:&str)->Option<String>{
 (token.len()==32 && token.bytes().all(|c|c.is_ascii_hexdigit())).then(||format!(r"\\.\pipe\mako-vault-v2-{token}"))
}
fn logon(process:HANDLE)->Option<(u32,i32)> {
 // SAFETY: the returned token is owned; TOKEN_STATISTICS is fixed-size.
 unsafe{
 let mut token=std::ptr::null_mut();
 if OpenProcessToken(process,TOKEN_QUERY,&mut token)==0{return None}
 let token=OwnedHandle::from_raw_handle(token);
 let mut stats:TOKEN_STATISTICS=std::mem::zeroed();
 let mut len=0;
 if GetTokenInformation(token.as_raw_handle(),TokenStatistics,(&raw mut stats).cast(),size_of::<TOKEN_STATISTICS>() as u32,&mut len)==0{return None}
 Some((stats.AuthenticationId.LowPart,stats.AuthenticationId.HighPart))
 }
}
fn peer(file:&File,server:bool)->Option<()>{
 let mut pid=0;
 let handle=file.as_raw_handle();
 // SAFETY: each handle remains live through the call, output lengths are in WCHARs.
 unsafe{
 let ok=if server{GetNamedPipeClientProcessId(handle,&mut pid)}else{GetNamedPipeServerProcessId(handle,&mut pid)};
 if ok==0{return None}
 let handle=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid);
 if handle.is_null(){return None}
 let proc=OwnedHandle::from_raw_handle(handle);
 if logon(proc.as_raw_handle())?!=logon(GetCurrentProcess())?{return None}
 let mut buf=vec![0u16;32768];
 let mut len=buf.len() as u32;
 if QueryFullProcessImageNameW(proc.as_raw_handle(),0,buf.as_mut_ptr(),&mut len)==0{return None}
 let actual=std::path::PathBuf::from(String::from_utf16(&buf[..len as usize]).ok()?);
 let target=std::env::current_exe().ok()?;
 #[cfg(not(test))]
 let target=target.with_file_name(if server{"mako-passwords.exe"}else{"mako-sonari.exe"});
 (actual.canonicalize().ok()?==target.canonicalize().ok()?).then_some(())
 }
}
fn send(file:&mut File,value:&impl Serialize)->Option<()>{
 let bytes=Zeroizing::new(serde_json::to_vec(value).ok()?);
 if bytes.len()>LIMIT{return None}
 file.write_all(&(bytes.len() as u32).to_le_bytes()).ok()?;
 file.write_all(&bytes).ok()
}
fn receive<T:serde::de::DeserializeOwned>(file:&mut File,until:Instant)->Option<T>{
 let mut read=|mut buf:&mut[u8]|{
 while !buf.is_empty(){
 if Instant::now()>=until{return None}
 let mut available=0u32;
 // SAFETY: the handle is a live pipe; the output is one u32.
 if unsafe{PeekNamedPipe(file.as_raw_handle(),std::ptr::null_mut(),0,std::ptr::null_mut(),&mut available,std::ptr::null_mut())}==0{return None}
 if available==0{std::thread::sleep(Duration::from_millis(15));continue}
 match file.read(buf){
 Ok(0)=>return None,
 Ok(n)=>buf=&mut buf[n..],
 Err(e) if e.raw_os_error()==Some(ERROR_NO_DATA as i32)||e.kind()==std::io::ErrorKind::WouldBlock=>std::thread::sleep(Duration::from_millis(15)),
 Err(_)=>return None
 }
 }
 Some(())
 };
 let mut len=[0;4];read(&mut len)?;
 let len=u32::from_le_bytes(len) as usize;
 if len>LIMIT{return None}
 let mut buf=Zeroizing::new(vec![0;len]);read(&mut buf)?;
 serde_json::from_slice(&buf).ok()
}


pub fn exchange(token:&str,request:Request,notify:impl FnOnce()->bool)->Option<Reply>{
 let path:Vec<_>=name(token)?.encode_utf16().chain([0]).collect();
 // SAFETY: null-terminated name, first local instance, non-inheritable handle.
 let handle=unsafe{CreateNamedPipeW(path.as_ptr(),PIPE_ACCESS_DUPLEX|FILE_FLAG_FIRST_PIPE_INSTANCE,
 PIPE_REJECT_REMOTE_CLIENTS|PIPE_NOWAIT,1,65536,65536,0,std::ptr::null())};
 if handle==INVALID_HANDLE_VALUE{return None}
 let mut file=unsafe{File::from_raw_handle(handle)};
 if !notify(){return None}
 let until=Instant::now()+Duration::from_secs(90);
 loop {
 if Instant::now()>=until{return None}
 // SAFETY: synchronous pipe, no OVERLAPPED needed.
 if unsafe{ConnectNamedPipe(handle,std::ptr::null_mut())}!=0{break}
 match unsafe{GetLastError()}{
 ERROR_PIPE_CONNECTED=>break,
 ERROR_PIPE_LISTENING=>std::thread::sleep(Duration::from_millis(40)),
 _=>return None,
 }
 }
 peer(&file,true)?;
 // Once the peer is verified both ends can stream large imports in blocking mode.
 if unsafe{SetNamedPipeHandleState(handle,&PIPE_WAIT,std::ptr::null(),std::ptr::null())}==0{return None}
 send(&mut file,&request)?;
 drop(request);
 // The wait is bounded by `PeekNamedPipe` in `receive`, so the handle stays in blocking mode.
 receive(&mut file,Instant::now()+Duration::from_secs(90))
}

#[cfg(test)]
pub fn accept(token:&str,deliver:impl FnOnce(Request,std::sync::mpsc::Sender<Reply>))->Option<()>{
 let mut file=OpenOptions::new().read(true).write(true)
 .custom_flags(SECURITY_SQOS_PRESENT|SECURITY_IDENTIFICATION).open(name(token)?).ok()?;
 peer(&file,false)?;
 let request=receive(&mut file,Instant::now()+Duration::from_secs(10))?;
 let (tx,rx)=std::sync::mpsc::channel();
 deliver(request,tx);
 let reply=rx.recv_timeout(Duration::from_secs(80)).unwrap_or(Reply::Cancelled);
 send(&mut file,&reply)
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn private_pipe_round_trip(){
 let token=format!("{:032x}",std::process::id());
 let other=token.clone();
 let result=exchange(&token,Request::Fill("example.test".into(),String::new()),move||{
 std::thread::spawn(move||{accept(&other,|r,tx|{
 if let Request::Fill(site,_) =r {let _=tx.send(Reply::Filled(Row{site,user:"a".into(),password:"dummy".into()}));}
 });});true});
 assert!(matches!(result,Some(Reply::Filled(row)) if row.site=="example.test" && row.password=="dummy"));
 assert!(name("../other").is_none());
 }
}
