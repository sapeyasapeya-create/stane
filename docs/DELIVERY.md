# Applying Stane to a project

[Overview](../README.md) · [Language reference](SPECIFICATION.md) · [Contribute](../CONTRIBUTING.md)

A team should be able to say **who asked for what, what the agents could do, which facts justified the decision and exactly what left the system**. This method can be tried with ordinary Rust, a mock service and recorded inputs before adopting any new syntax.

Start with [an offline scenario](guides/controls.md). Agree on the outcome before testing the agent. Compare the decision with the actual number of effects recorded independently at the destination.

## Use the method without Stane

Keep a short decision record alongside the workflow. A test in any language can use it. For example, a housing team could write down the following before it chooses a model or connector.

| Question | Inspection request |
| --- | --- |
| What can the agent propose? | Request an inspection for one open repair. |
| What evidence counts? | The repairs register owns status and existing bookings. A reviewer authorises this exact request. |
| What would prove the control works? | With a visit already booked, even an approved request returns `Reject(DuplicateVisit)` and the queue receives zero new entries. |
| Who can act? | A separate writer with exclusive access to the queue. |
| What if a reply is lost? | Check the original receipt before trying again. Count the destination records independently. |

Try the [housing example](guides/applications.md) to see how a scenario tests the rule. In a deployed service, inspect the actual queue separately. The compiler cannot guarantee which credentials a host gives its agents.

## Start with one decision

Ask the person consuming the result to complete this sentence in their own words.

> For this purpose, I authorise this service to use these sources, take these actions and send this result to these recipients. If any condition is uncertain, this named person or team takes over.

Ask the developer to show where each clause is enforced. Ask someone independent to try a case that should fail. If a clause relies solely on a prompt, document the gap before adding another agent.

| Stage | Accountable role | What the team produces | Ready to proceed when |
| --- | --- | --- | --- |
| Define the outcome | Service owner and intended user | A single purpose, permitted outputs, exclusions, benefit measure and manual alternative | The user can describe both a useful result and an unacceptable one. |
| Draw the boundary | Architect and resource owner | Every reader, writer, credential, queue, export, child job, log and administrative path | The protected system can refuse direct access and the workload cannot alter its supervisor. |
| Write the rules | Developer and domain specialist | Typed inputs, known recipients, checkable predicates, exact return view, budget and stop conditions | The team identifies which facts are independent and which are agent claims. |
| Test failures | Independent reviewer | Expected requests, decisions, receipts and forbidden effects, including upstream faults | The destination's observations agree with the expected outcomes. No unapproved disclosure. |
| Evaluate usefulness | Actual users and service owner | A comparison with the existing process, including errors, delay, workload and missed cases | Users understand the decision, can challenge it and see a measurable benefit. |
| Operate and revise | Operations and policy owners | Approved version, evidence retention, monitoring, escalation, revocation and fallback plan | Owners can stop new operations, reconcile unfinished work and retest after a change. |
