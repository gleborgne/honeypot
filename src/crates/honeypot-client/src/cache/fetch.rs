use super::*;

pub(super) fn fetch(
    client: &dyn ServiceClient,
    key: &Key,
    batch: &BoardReads,
) -> ClientResult<Value> {
    Ok(match key {
        Key::Projects => Value::Projects(client.projects_in(batch)?),
        Key::Accounts => Value::Accounts(Box::new(client.accounts()?)),
        Key::Groups => Value::Groups(client.project_tree()?),
        Key::Counters => Value::Counters(client.counters_in(batch)?),
        Key::Kanban => Value::Kanban(client.kanban_in(batch)?),
        Key::ClosedTasks => Value::ClosedTasks(client.closed_tasks()?),
        Key::Inbox => Value::Inbox(client.inbox()?),
        Key::Concierge => Value::Concierge(client.concierge()?.map(Box::new)),
        Key::Execution(task) => Value::Execution(client.execution(task)?.map(Box::new)),
        Key::ExecutionRecord(task) => {
            Value::Execution(client.execution_record(task)?.map(Box::new))
        }
        Key::Log(execution) => Value::Log(client.log(execution)?),
        Key::Diff(execution) => Value::Diff(client.diff(execution)?),
        Key::Review(task) => Value::Review(Box::new(client.review(task)?)),
        Key::Orchestrations => Value::Orchestrations(client.orchestrations()?),
        Key::OrchestrationsIn(project) => {
            Value::Orchestrations(client.orchestrations_in(project.as_ref())?)
        }
        Key::Agents(project) => Value::Agents(client.agents(project.as_ref())?),
        Key::Settings(project) => Value::Settings(Box::new(client.project_settings(project)?)),
        Key::Chats(project) => Value::Chats(client.chats(project)?),
        Key::Chat(chat) => Value::Chat(Box::new(client.chat(chat)?)),
        Key::Sessions(execution) => Value::Sessions(client.sessions(execution)?),
        Key::Transcript(execution, agent) => {
            Value::Transcript(client.shared_transcript(execution, agent)?)
        }
        Key::Recent(execution, agent, limit) => {
            Value::Transcript(client.shared_recent_transcript(execution, agent, *limit)?)
        }
        Key::TaskInfo(task) => Value::TaskInfo(Box::new(client.task_info(task)?)),
        Key::ExecutionById(task, execution) => {
            Value::Execution(Some(Box::new(client.execution_by_id(task, execution)?)))
        }
        Key::Quotas => Value::Quotas(client.quotas()?),
        Key::LaunchPreview(question) => {
            Value::LaunchPreview(Box::new(client.launch_preview(question)?))
        }
        Key::Code(question) => Value::Code(client.code(question)?),
        Key::CodeHere(question) => Value::Code(client.code_here(question)?),
        Key::Origins => Value::Origins(client.origins()?),
        Key::TaskAttachments(project, task) => {
            Value::TaskAttachments(client.task_attachments(project, task)?)
        }
        Key::Board => Value::Board(client.board()?),
        Key::Visit => Value::Visit(client.visit()?),
        Key::Tries => Value::Tries(client.tries()?),
        Key::Logbook(task) => Value::Logbook(Box::new(client.logbook(task)?)),
        Key::BoardTask(task) => Value::BoardTask(Box::new(client.board_task(task)?)),
        Key::Thread(task) => Value::Thread(Box::new(client.thread(task)?)),
        Key::TaskAgents(task) => Value::TaskAgents(client.task_agents(task)?),
        Key::Documents(task) => Value::Documents(client.documents(task)?),
        Key::Document(task, name) => Value::Document(Box::new(client.document(task, name)?)),
        Key::Notes(task) => Value::Notes(client.notes(task)?),
        Key::Results(key) => Value::Results(results::fetch(client, key)?),
        Key::Points(key) => Value::Points(points::fetch(client, key)?),
        Key::Sheet(key) => Value::Sheet(project_sheet::fetch(client, key)?),
        Key::AgentReview(key) => Value::AgentReview(agent_review::fetch(client, key)?),
        Key::Team(key) => Value::Team(team::fetch(client, key)?),
        Key::Places(task) => Value::Places(client.places(task)?),
        Key::Folder(task, place, path) => Value::Folder(client.folder(task, place, path)?),
        Key::FoundFiles(task, query) => Value::FoundFiles(client.find_files(task, query)?),
        Key::File(task, place, path) => Value::File(client.file(task, place, path)?),
        Key::FileDiff(task, place, path) => Value::Diff(client.file_diff(task, place, path)?),
        Key::SignIn(harness) => Value::SignIn(client.sign_in(harness)?),
    })
}
