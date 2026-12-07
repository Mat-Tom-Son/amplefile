//! Public writes and their effects on two otherwise ordinary scratch folders.
use super::*;
use std::collections::BTreeMap;
struct Journey<'a> {
    app: &'a App,
    checks: BTreeMap<String,Value>,
}
impl Journey<'_> {
    fn call(&mut self, name:&str,args:&[&str],success:bool)->Result<Value> {
        let (check,reply)=contracts::probe(self.app,args)?;
        ensure(reply["ok"]==success,&format!("Unexpected {name}: {reply}"))?;
        self.checks.insert(name.into(),check);
        Ok(reply)
    }
    fn act(&mut self,name:&str,args:&[&str])->Result<Value>{self.call(name,args,true)}
}
pub(super) fn run(app:&App, output:&Path)->Result<()> {
    let mut j=Journey{app,checks:BTreeMap::new()};
    let temp=tempfile::Builder::new().prefix("mutation-journey-").tempdir_in(&app.root)?;
    let source=temp.path().join("Materials");
    let target=temp.path().join("Delivery");
    fs::create_dir(&source)?;
    fs::create_dir(&target)?;
    fs::create_dir(target.join("Inbox"))?;
    let data=b"Exact public command compatibility fixture.\n";
    let input=temp.path().join("sample.txt");
    fs::write(&input,data)?;
    let a=j.act("register",&["connected-folders","register","--path",source.to_str().unwrap()])?;
    let b=j.act("register-second",&["connected-folders","register","--path",target.to_str().unwrap()])?;
    let owner=string(&a["data"]["connectedFolder"],"id")?;
    let other=string(&b["data"]["connectedFolder"],"id")?;
    j.act("role-set",&["connected-folders","role","set","--connected-folder",owner,"--purpose","Review materials"])?;
    j.act("instructions-set",&["connected-folders","worker","instructions","--connected-folder",owner,"--instructions","Keep filenames descriptive."])?;
    j.act("mkdir",&["files","mkdir","--connected-folder",owner,"--path","Filed"])?;
    let create=j.act("create",&["files","create","--connected-folder",owner,"--path","draft.txt"])?;
    let receipt=string(&create,"receiptId")?;
    j.call("refuse-replay",&["files","create","--connected-folder",owner,"--path","second.txt","--request-id",receipt],false)?;
    ensure(!source.join("second.txt").exists(),"Replayed act created a file")?;
    j.act("receipt",&["receipts","show","--id",receipt])?;
    j.act("add",&["files","add","--connected-folder",owner,"--from",input.to_str().unwrap()])?;
    ensure(fs::read(source.join("sample.txt"))?==data,"Import changed bytes")?;
    j.act("rename",&["files","rename","--connected-folder",owner,"--path","draft.txt","--name","renamed.txt"])?;
    j.act("move",&["files","move","--connected-folder",owner,"--path","renamed.txt","--to","Filed"])?;
    ensure(source.join("Filed/renamed.txt").is_file() && !source.join("renamed.txt").exists(),"Move changed the wrong entry")?;
    j.act("history-save",&["history","save","--connected-folder",owner,"--label","Before delivery"])?;
    let declaration=temp.path().join("delivery.json");
    let unique = temp.path().file_name().unwrap().to_string_lossy().to_ascii_lowercase();
    let automation_id=format!("automation-{unique}");
    let id=automation_id.as_str();
    fs::write(&declaration, serde_json::to_vec(&json!({
        "kind":"amplefile.automation","version":4,"id":id,"createdAt":"2026-12-07T00:00:00.000Z","createdBy":"human","title":"Deliver Materials","trigger":{"kind":"manual"},
        "steps":[{"id":"copy","kind":"files","fromConnectedFolder":owner,"from":{"kind":"paths","paths":["sample.txt"]},"toConnectedFolder":other,"to":"Inbox"}]
    }))?)?;
    let def=declaration.to_str().unwrap();
    j.act("automation-enable",&["automations","enable","--proposal",def])?;
    let second=j.act("automation-enable-again",&["automations","enable","--proposal",def])?;
    ensure(second["data"]["alreadyEnabled"]==true,"Identical Automation lost its original grant")?;
    j.act("automation-show",&["automations","show","--automation",id])?;
    j.act("automation-list",&["automations","list"])?;
    let started=j.act("automation-run",&["automations","run","--automation",id])?;
    let run=string(&started["data"]["run"],"runId")?;
    let done=j.act("automation-wait",&["automations","wait","--automation",id,"--run",run,"--timeout","30"])?;
    ensure(done["data"]["run"]["outcome"]=="success" && fs::read(target.join("Inbox/sample.txt"))?==data, "Automation or delivered bytes differ")?;
    j.act("automation-status",&["automations","status","--automation",id,"--run",run])?;
    j.act("automation-receipts",&["automations","receipts","--automation",id])?;
    j.call("automation-stop-idle",&["automations","stop","--automation",id],false)?;
    j.act("automation-disable",&["automations","disable","--automation",id])?;
    j.act("automation-delete",&["automations","delete","--automation",id])?;
    j.act("delete",&["files","delete","--connected-folder",owner,"--path","sample.txt"])?;
    ensure(!source.join("sample.txt").exists(),"Delete left the file in place")?;
    j.act("unregister",&["connected-folders","unregister","--connected-folder",owner])?;
    j.act("unregister-second",&["connected-folders","unregister","--connected-folder",other])?;
    ensure(target.join("Inbox/sample.txt").is_file(),"Disconnect removed linked content")?;
    let report=json!({"scenario":"CLI-02 released and native file and Automation effects","variant":if app.release{"released"}else{"native"},"cliSha256":sha(&app.cli)?,"checks":j.checks});
    serde_json::to_writer_pretty(fs::OpenOptions::new().write(true).create_new(true).open(output)?,&report)?;
    Ok(())
}
