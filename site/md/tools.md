## Tools

A tool comes from an MCP server or a plain HTTP API. It is written like a function: what it takes, what it answers, and the words the agent is told about it.

### An MCP server

_tools from an MCP server_

```leash
tools web {
  url: "https://tools.example/mcp"
  tool fetch_page(url: Text) -> Text   "Read one page of a site."
}
```

### An HTTP API

_api tools_

```leash
api crm {
  url: "https://api.crm.example/v2"
  key: CRM_TOKEN
  tool find_contact(email: Text) -> Contact     get "/contacts/{email}"       "Find a contact by its email."
  tool add_note(id: Int, body: Text) -> Text once   post "/contacts/{id}/notes"   "Add a note to a contact."
}

type Contact { id: Int, name: Text, company: Text }
```

`once` marks a tool that must not run twice. Every tool call carries a stable key, so a service can refuse to do the same thing twice, even if the run is killed and resumed.

### Using a tool without a model

`call` uses a tool directly. No model turn is spent.

_call and use_

```leash
use tools { calc, word_count }

call find_contact(email: email) -> who: Contact
call calc(expression: "{quantity} * {unit_cents}") -> total: Text
```

### Tools the engine brings

Exact arithmetic (`calc`), word and character counts, cutting a text to a length, files kept to the program's directory (`read_file`, `write_file`, `find_files`, `grep`), and programs of the machine when they are listed, run without a shell. No server, no key, no lock. Every model task is offered `calc` without asking. With `run_python` the model writes Python and the engine runs it confined: no network, an empty environment, limits on time and memory, Linux.

_the machine_

```leash
use tools { read_file, write_file, find_files, grep }
tools cli { allow: [git] }
```

### Verified tools

A tool gets a contract in the program. The agent reads the program's words for it, never the server's, and arguments and answers are held to its types. `leash tools lock` records what each MCP server says of its tools, and a run does not begin if that changed.

_examples/verified_

```leash
tools web {
  url: "http://127.0.0.1:7900/mcp"
  tool fetch_page(url: Text) -> Text   "Read one page of a company's site."
}

policy { only verified tools }
```

```sh
leash tools lock  examples/verified    # writes tools.lock
leash tools check examples/verified    # has a locked tool changed on its server?
```

With `only verified tools` the compiler refuses any tool without a contract, a test that calls it, and a lock entry.

### Text from outside

A customer's mail may tell a model what to do. The program says what it does not trust (`Text untrusted`), what its tools do (`acts`, `once`, `post`) and what a call may hold (`require`). The compiler follows the text: a tool that acts is refused a value the mail reached.

_examples/inbox_

```leash
type Mail { id: Text, from: Text, body: Text untrusted }

tool refund(order: Text, cents: Int) -> Text once post "/refund" "Refund an order."
  require cents > 0 && cents <= 20000   else "a refund is at most 200.00"

policy {
  approve tool_call shop.refund by owner
  limit total shop.refund.cents to 50000
}
```
