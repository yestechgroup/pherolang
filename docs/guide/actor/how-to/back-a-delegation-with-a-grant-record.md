---
title: Back a delegation with a grant record
description: Let an advisor firm read a client organization's records only while an active grant record admits it.
type: how-to
language: actor
section: how-to
order: 30
status: stable
docStatus: complete
audience: [application developer]
prerequisites: [docs/guide/actor/concepts/static-and-data-backed-delegations.md]
related: [docs/guide/actor/how-to/generate-and-validate-cedar-policies.md, docs/guide/actor/reference/actor-policies.md]
lastReviewed: 2026-12-16
---

# Back a delegation with a grant record

Use this page when one organization admits another to some of its records, and
the admission is data the first organization controls. When you are done,
the delegated permits hold only while a matching grant record exists.

## Problem

Client organizations own leave records. An accounting firm advises several of
them. An advisor may read a client's leave balances and leave requests only
while that client has an active, unexpired advisor-access record for the
advisor's firm that lists the capability. Revoking the record revokes the
access, with no policy change.

## Prerequisites

- [Static and data-backed delegations](../concepts/static-and-data-backed-delegations.md)
  read once.
- A domain model with the organization that owns the records, the advisor's
  firm, and the records themselves; each record class has exactly one
  single-valued reference to the owning organization.

## Solution

**1. Model the grant record.** It refers to the advisor's firm and to the
client organization, carries the admitted capability names as a set, and
holds whatever the `while` condition reads. An enum scope needs one literal
per delegated capability.

```mox,fragment
enum AdvisoryScope {
    ReadLeaveBalance = 0
    ReadLeaveRequest = 1
}

class AdvisorAccess {
    id String advisorAccessId
    refers AdvisorFirm[1] advisorFirm
    refers Organization[1] clientOrganization
    AdvisoryScope[] scope { set }
    AdvisorAccessStatus accessStatus
    date expiresOn
}
```

**2. Name the tenant and the delegate's membership.** `tenant` names the
class that owns the block's records; `member of` names what a session of the
delegate acts for.

```mox,fragment
tenant Organization
actor Advisor member of AdvisorFirm
```

**3. Grant the owner the capabilities.** A data-backed delegation confers the
`from` actor's authority, so every delegated permit must be one of its
effective permits.

```mox,fragment
grant Owner {
    permit ReadLeaveBalance
    permit ReadLeaveRequest
}
```

**4. Declare the delegation with its `via` clause.** `via` follows `from`,
`to`, and `purpose`, and precedes every entry; its sub-clauses appear in the
order `grantee`, `grantor`, `while`, `scope`. Entries are `permit` only, and
keep their own guards and obligations.

```mox,fragment
delegation AdvisorRead {
    from Owner
    to Advisor
    purpose AdvisoryServices
    via AdvisorAccess
        grantee advisorFirm
        grantor clientOrganization
        while (accessStatus == AdvisorAccessStatus.Active && expiresOn >= today)
        scope scope
    permit ReadLeaveBalance obligation audit
    permit ReadLeaveRequest when (days > 0)
}
```

**5. Check the model.** The compiler checks each piece against the domain:
the grant record's references, the scope's type, the tenant reference on every
delegated record class, and that `today` is not shadowed.

```sh
pherolang check leave.mox
```

## Example

The complete model, with the policy inline:

```mox
package leave

class Organization {
    id String organizationId
}

class AdvisorFirm {
    id String advisorFirmId
}

enum AdvisorAccessStatus {
    Invited = 0
    Active = 1
    Revoked = 2
}

enum AdvisoryScope {
    ReadLeaveBalance = 0
    ReadLeaveRequest = 1
}

class AdvisorAccess {
    id String advisorAccessId
    refers AdvisorFirm[1] advisorFirm
    refers Organization[1] clientOrganization
    AdvisoryScope[] scope { set }
    AdvisorAccessStatus accessStatus
    date expiresOn
}

class LeaveBalance {
    id String leaveBalanceId
    refers Organization[1] organization
    int days
}

class LeaveRequest {
    id String leaveRequestId
    refers Organization[1] organization
    int days
}

actors Leave {
    tenant Organization
    actor Owner
    actor Advisor member of AdvisorFirm
    purpose AdvisoryServices
    obligation audit

    capability ReadLeaveBalance on LeaveBalance
    capability ReadLeaveRequest on LeaveRequest
    capability ApproveLeaveRequest on LeaveRequest

    grant Owner {
        permit ReadLeaveBalance
        permit ReadLeaveRequest
        permit ApproveLeaveRequest
    }

    delegation AdvisorRead {
        from Owner
        to Advisor
        purpose AdvisoryServices
        via AdvisorAccess
            grantee advisorFirm
            grantor clientOrganization
            while (accessStatus == AdvisorAccessStatus.Active && expiresOn >= today)
            scope scope
        permit ReadLeaveBalance obligation audit
        permit ReadLeaveRequest when (days > 0)
    }
}
```

The owner may approve leave requests; the advisor may not, because the
delegation does not list `ApproveLeaveRequest` and the advisor holds no grant
of its own. A data-backed delegation never narrows authority, so a `forbid`
entry in it is refused:

```mox,invalid=E0760
package leave

class Organization {
    id String organizationId
}

class AdvisorFirm {
    id String advisorFirmId
}

class AdvisorAccess {
    id String advisorAccessId
    refers AdvisorFirm[1] advisorFirm
    refers Organization[1] clientOrganization
}

class LeaveBalance {
    id String leaveBalanceId
    refers Organization[1] organization
}

actors Leave {
    tenant Organization
    actor Owner
    actor Advisor member of AdvisorFirm
    capability ReadLeaveBalance on LeaveBalance

    grant Owner {
        permit ReadLeaveBalance
    }

    delegation AdvisorRead {
        from Owner
        to Advisor
        via AdvisorAccess
            grantee advisorFirm
            grantor clientOrganization
        forbid ReadLeaveBalance
    }
}
```

## Related reference

- [Actor policies](../reference/actor-policies.md) — the data-backed
  delegation rules and their diagnostics.
- [Generate and validate Cedar policies](generate-and-validate-cedar-policies.md)
  — the request context the host supplies for the grant record.
- [The Cedar engineering reference](../../../CEDAR.md#data-backed-delegations)
  — the generated policies and the host contract in full.
