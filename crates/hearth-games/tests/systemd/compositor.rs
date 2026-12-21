//! A Wayland server offering only `wp_security_context_manager_v1`, for runs without the
//! real compositor. It records every context; a game's own connection is not needed, since
//! the probe engine only checks that the context socket accepts connections.

use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use rustix::event::{PollFd, PollFlags, poll};
use wayland_protocols::wp::security_context::v1::server::{
    wp_security_context_manager_v1::{self, WpSecurityContextManagerV1},
    wp_security_context_v1::{self, WpSecurityContextV1},
};
use wayland_server::backend::ClientData;
use wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, ListeningSocket, New,
};

#[derive(Clone, Default, Debug)]
pub struct Context {
    pub sandbox_engine: Option<String>,
    pub app_id: Option<String>,
    pub instance_id: Option<String>,
    pub committed: bool,
    /// The creator hung up `close_fd`: the context no longer accepts connections.
    pub closed: bool,
}

pub type Contexts = Arc<Mutex<Vec<Context>>>;

/// Serves on `socket` from a thread of its own until the process exits.
pub fn spawn(socket: &Path) -> anyhow::Result<Contexts> {
    let listener = ListeningSocket::bind_absolute(socket.to_owned())?;
    let mut display = Display::<State>::new()?;
    display
        .handle()
        .create_global::<State, WpSecurityContextManagerV1, ()>(1, ());
    let contexts = Contexts::default();
    let mut state = State {
        contexts: contexts.clone(),
        listeners: Vec::new(),
    };
    thread::spawn(move || -> anyhow::Result<()> {
        loop {
            let hung_up: Vec<usize> = {
                let open: Vec<_> = state
                    .listeners
                    .iter()
                    .enumerate()
                    .filter_map(|(index, fds)| Some((index, fds.as_ref()?)))
                    .collect();
                let mut fds = vec![
                    PollFd::new(&listener, PollFlags::IN),
                    PollFd::from_borrowed_fd(display.backend().poll_fd(), PollFlags::IN),
                ];
                fds.extend(
                    open.iter()
                        .map(|(_, (_, close))| PollFd::new(close, PollFlags::empty())),
                );
                poll(&mut fds, None)?;
                open.iter()
                    .zip(&fds[2..])
                    .filter(|(_, fd)| fd.revents().contains(PollFlags::HUP))
                    .map(|((index, _), _)| *index)
                    .collect()
            };
            for index in hung_up {
                state.listeners[index] = None;
                state.edit(index, |context| context.closed = true);
            }
            if let Some(stream) = listener.accept()? {
                display
                    .handle()
                    .insert_client(stream, Arc::new(ClientState))?;
            }
            display.dispatch_clients(&mut state)?;
            display.flush_clients()?;
        }
    });
    Ok(contexts)
}

struct State {
    contexts: Contexts,
    /// Listening socket and close fd of each context, by index, until the close fd hangs up.
    listeners: Vec<Option<(OwnedFd, OwnedFd)>>,
}

impl State {
    fn edit(&self, index: usize, edit: impl FnOnce(&mut Context)) {
        if let Some(context) = self
            .contexts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(index)
        {
            edit(context);
        }
    }
}

struct ClientState;

impl ClientData for ClientState {}

impl GlobalDispatch<WpSecurityContextManagerV1, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<WpSecurityContextManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(manager, ());
    }
}

impl Dispatch<WpSecurityContextManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WpSecurityContextManagerV1,
        request: wp_security_context_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wp_security_context_manager_v1::Request::CreateListener {
            id,
            listen_fd,
            close_fd,
        } = request
        {
            let mut contexts = state
                .contexts
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            data_init.init(id, contexts.len());
            contexts.push(Context::default());
            state.listeners.push(Some((listen_fd, close_fd)));
        }
    }
}

impl Dispatch<WpSecurityContextV1, usize> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WpSecurityContextV1,
        request: wp_security_context_v1::Request,
        &index: &usize,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match request {
            wp_security_context_v1::Request::SetSandboxEngine { name } => {
                state.edit(index, |context| context.sandbox_engine = Some(name));
            }
            wp_security_context_v1::Request::SetAppId { app_id } => {
                state.edit(index, |context| context.app_id = Some(app_id));
            }
            wp_security_context_v1::Request::SetInstanceId { instance_id } => {
                state.edit(index, |context| context.instance_id = Some(instance_id));
            }
            wp_security_context_v1::Request::Commit => {
                state.edit(index, |context| context.committed = true)
            }
            _ => {}
        }
    }
}
