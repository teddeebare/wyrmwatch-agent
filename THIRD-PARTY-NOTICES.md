# Third-party notices

The agent is written from specifications and from recordings of real machines. What it takes from other projects
is listed here.

## Libraries built into the binary

`Cargo.lock` pins them all. Those that matter for security:

| Library | Used for | Licence |
|---|---|---|
| [rustls](https://github.com/rustls/rustls) | TLS 1.3 | Apache-2.0, ISC or MIT |
| [rustls-webpki](https://github.com/rustls/webpki) | checking the handshake's signature | ISC |
| [ring](https://github.com/briansmith/ring) | encryption, signing and random numbers | Apache-2.0 and ISC |
| [serde](https://serde.rs), serde_json | reading and writing JSON | MIT or Apache-2.0 |

Each release must ship their licence texts beside the binary.

## ipmitool

The wording of the sensor states in `crates/collectors/ipmi/src/states.rs` follows the tables in
`include/ipmitool/ipmi_sel.h` of [ipmitool](https://github.com/ipmitool/ipmitool).

```
Copyright (c) 2003 Sun Microsystems, Inc.  All Rights Reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

Redistribution of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

Redistribution in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

Neither the name of Sun Microsystems, Inc. or the names of
contributors may be used to endorse or promote products derived
from this software without specific prior written permission.

This software is provided "AS IS," without a warranty of any kind.
ALL EXPRESS OR IMPLIED CONDITIONS, REPRESENTATIONS AND WARRANTIES,
INCLUDING ANY IMPLIED WARRANTY OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE OR NON-INFRINGEMENT, ARE HEREBY EXCLUDED.
SUN MICROSYSTEMS, INC. ("SUN") AND ITS LICENSORS SHALL NOT BE LIABLE
FOR ANY DAMAGES SUFFERED BY LICENSEE AS A RESULT OF USING, MODIFYING
OR DISTRIBUTING THIS SOFTWARE OR ITS DERIVATIVES.  IN NO EVENT WILL
SUN OR ITS LICENSORS BE LIABLE FOR ANY LOST REVENUE, PROFIT OR DATA,
OR FOR DIRECT, INDIRECT, SPECIAL, CONSEQUENTIAL, INCIDENTAL OR
PUNITIVE DAMAGES, HOWEVER CAUSED AND REGARDLESS OF THE THEORY OF
LIABILITY, ARISING OUT OF THE USE OF OR INABILITY TO USE THIS SOFTWARE,
EVEN IF SUN HAS BEEN ADVISED OF THE POSSIBILITY OF SUCH DAMAGES.
```
