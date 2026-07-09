// SPDX-License-Identifier: AGPL-3.0-only

// Route table: public pages under PublicLayout (the face), admin under
// AdminLayout (session-gated). URL shapes for /rsvp/confirm and
// /rsvp/manage are contracts with the server's emails.
import { Navigate, Route, BrowserRouter, Routes } from "react-router-dom";
import { AdminLayout } from "./pages/admin/AdminLayout";
import { DashboardPage } from "./pages/admin/DashboardPage";
import { EventDetailPage } from "./pages/admin/EventDetailPage";
import { EventNewPage } from "./pages/admin/EventNewPage";
import { LoginPage } from "./pages/admin/LoginPage";
import { SettingsPage } from "./pages/admin/SettingsPage";
import { SourcesPage } from "./pages/admin/SourcesPage";
import { EventPage } from "./pages/public/EventPage";
import { HomePage } from "./pages/public/HomePage";
import { OccurrencePage } from "./pages/public/OccurrencePage";
import { PublicLayout } from "./pages/public/PublicLayout";
import { RsvpConfirmPage } from "./pages/public/RsvpConfirmPage";
import { RsvpManagePage } from "./pages/public/RsvpManagePage";

export default function App() {
  return (
    <BrowserRouter>
      <Routes>
        <Route element={<PublicLayout />}>
          <Route index element={<HomePage />} />
          <Route path="events/:id" element={<EventPage />} />
          <Route path="o/:instanceId" element={<OccurrencePage />} />
          <Route path="rsvp/confirm" element={<RsvpConfirmPage />} />
          <Route path="rsvp/manage" element={<RsvpManagePage />} />
        </Route>
        <Route path="admin/login" element={<LoginPage />} />
        <Route path="admin" element={<AdminLayout />}>
          <Route index element={<DashboardPage />} />
          <Route path="events/new" element={<EventNewPage />} />
          <Route path="events/:id" element={<EventDetailPage />} />
          <Route path="sources" element={<SourcesPage />} />
          <Route path="settings" element={<SettingsPage />} />
        </Route>
        <Route path="*" element={<Navigate to="/" replace />} />
      </Routes>
    </BrowserRouter>
  );
}
