//! Binding the per-instance endpoint.

use crate::{Instance, endpoint_name};
use interprocess::local_socket::tokio::Listener;
use interprocess::local_socket::traits::Stream as _;
use interprocess::local_socket::{
    GenericNamespaced, Listener as GuiListener, ListenerOptions, Name, Stream as GuiStream,
    ToNsName,
};
use std::io;

/// Pipe DACL: full access for the current user's SID and SYSTEM, nothing else; `P` blocks
/// inherited ACEs. The explicit user SID (rather than `OW`, the owner) matters when the daemon
/// runs elevated: its default owner is then BUILTIN\Administrators, which the same user's
/// normal token holds only as deny-only.
#[cfg(windows)]
fn pipe_sddl() -> io::Result<String> {
    Ok(format!(
        "D:P(A;;GA;;;{})(A;;GA;;;SY)",
        crate::instance::user_id()?
    ))
}

/// The endpoint's local-socket name (`\\.\pipe\tavo-{user SID}-{instance}` on Windows).
pub(crate) fn socket_name(instance: &Instance) -> io::Result<Name<'static>> {
    endpoint_name(instance)?.to_ns_name::<GenericNamespaced>()
}

/// Binds the instance's endpoint, reachable only by the current user and SYSTEM.
///
/// On Windows remote clients are rejected, and the first pipe instance is created exclusively
/// (interprocess always sets `FILE_FLAG_FIRST_PIPE_INSTANCE`), so binding fails if the name is
/// already taken, by a second daemon or a squatter.
pub fn bind(instance: &Instance) -> io::Result<Listener> {
    options(socket_name(instance)?)?.create_tokio()
}

/// The window's pipe: the endpoint's name plus `-gui`.
fn gui_socket_name(instance: &Instance) -> io::Result<Name<'static>> {
    format!("{}-gui", endpoint_name(instance)?).to_ns_name::<GenericNamespaced>()
}

/// Binds the window's pipe, with the same access as [`bind`]'s. Blocking, so the window needs no
/// async runtime for it.
pub fn bind_gui(instance: &Instance) -> io::Result<GuiListener> {
    options(gui_socket_name(instance)?)?.create_sync()
}

/// Connects to the open window's pipe. Blocking: a busy pipe waits without end, so the caller
/// bounds the wait.
pub fn connect_gui(instance: &Instance) -> io::Result<GuiStream> {
    GuiStream::connect(gui_socket_name(instance)?)
}

/// Listener options for `name`, reachable only by the current user and SYSTEM.
fn options(name: Name<'static>) -> io::Result<ListenerOptions<'static>> {
    let options = ListenerOptions::new().name(name);
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        options.security_descriptor(security_descriptor(&pipe_sddl()?)?)
    };
    Ok(options)
}

#[cfg(windows)]
fn security_descriptor(
    sddl: &str,
) -> io::Result<interprocess::os::windows::security_descriptor::SecurityDescriptor> {
    let sddl = widestring::U16CString::from_str(sddl).map_err(io::Error::other)?;
    interprocess::os::windows::security_descriptor::SecurityDescriptor::deserialize(&sddl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{LineClient, unique_instance};
    use interprocess::local_socket::traits::tokio::Listener as _;

    #[tokio::test]
    async fn bound_endpoint_admits_the_creating_user() {
        let instance = unique_instance();
        let listener = bind(&instance).unwrap();
        let accept = tokio::spawn(async move { listener.accept().await.map(drop) });
        let _client = LineClient::connect(&instance).await;
        tokio::time::timeout(std::time::Duration::from_secs(2), accept)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn pipe_dacl_is_user_and_system_only() {
        use interprocess::os::windows::security_descriptor::AsSecurityDescriptorExt;
        const DACL_SECURITY_INFORMATION: u32 = 4;
        let sddl = pipe_sddl().unwrap();
        let sid = crate::instance::user_id().unwrap();
        assert_eq!(sddl, format!("D:P(A;;GA;;;{sid})(A;;GA;;;SY)"));
        let sd = security_descriptor(&sddl).unwrap();
        let dacl = sd
            .serialize(DACL_SECURITY_INFORMATION, |s| s.to_string_lossy())
            .unwrap();
        // Windows prints the built-in Administrator (RID 500, the CI runner's account) as "LA".
        let expected = if sid.ends_with("-500") {
            sddl.replace(sid, "LA")
        } else {
            sddl.clone()
        };
        assert_eq!(dacl, expected);
    }

    /// Control for the test above: interprocess really applies the descriptor, so a pipe whose
    /// DACL admits only SYSTEM refuses us.
    #[cfg(windows)]
    #[tokio::test]
    async fn security_descriptor_is_applied_to_the_pipe() {
        use interprocess::local_socket::tokio::Stream;
        use interprocess::local_socket::traits::tokio::Stream as _;
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        let instance = unique_instance();
        let _listener = ListenerOptions::new()
            .name(socket_name(&instance).unwrap())
            .security_descriptor(security_descriptor("D:P(A;;GA;;;SY)").unwrap())
            .create_tokio()
            .unwrap();
        let err = Stream::connect(socket_name(&instance).unwrap())
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        // The client helper turns that into a hint rather than a bare I/O error.
        assert!(matches!(
            crate::connect(&instance).await,
            Err(crate::ConnectError::AccessDenied)
        ));
    }

    #[test]
    fn gui_pipe_is_its_own_endpoint() {
        let instance = unique_instance();
        // No tokio runtime here: the window has none.
        let _gui = bind_gui(&instance).unwrap();
        assert!(bind_gui(&instance).is_err());
        assert!(connect_gui(&instance).is_ok());
        // The daemon's name is still free.
        assert!(
            ListenerOptions::new()
                .name(socket_name(&instance).unwrap())
                .create_sync()
                .is_ok()
        );
    }

    #[tokio::test]
    async fn second_bind_of_the_same_instance_fails() {
        let instance = unique_instance();
        let _first = bind(&instance).unwrap();
        assert!(
            bind(&instance).is_err(),
            "first-pipe-instance should refuse a second listener"
        );
    }
}
