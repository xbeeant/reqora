package com.xbeeant.reqora.server.workspace;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.mockStatic;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;
import static org.mockito.Mockito.when;

import com.xbeeant.reqora.server.audit.AuditService;
import com.xbeeant.reqora.server.common.BizException;
import com.xbeeant.reqora.server.common.CurrentUser;
import com.xbeeant.reqora.server.config.AppProperties;
import com.xbeeant.reqora.server.project.ProjectAccess;
import java.util.List;
import java.util.Map;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.mockito.ArgumentCaptor;
import org.mockito.MockedStatic;

/**
 * Delta-cursor visibility of rows the server merged but did not apply.
 *
 * <p>A client with a stale clock uploads a row the server rejects. The client's
 * post-upload delta pull uses the same cursor; if the rejected row keeps its old
 * rowVersion, the server winner is invisible and threeWayMerge re-applies the
 * stale local edit forever (src/store/workspace/slices/cloud.ts:332-415).</p>
 */
class WorkspaceRowCursorTest {

    private static final long PROJECT = 7L;

    private final WorkspaceRowMapper rowMapper = mock(WorkspaceRowMapper.class);
    private final WorkspaceMetaMapper metaMapper = mock(WorkspaceMetaMapper.class);
    private final WorkspaceObjectMapper objectMapper = mock(WorkspaceObjectMapper.class);
    private final ProjectAccess projectAccess = mock(ProjectAccess.class);
    private final AuditService auditService = mock(AuditService.class);
    private final AppProperties properties = new AppProperties();
    private WorkspaceService service;

    @BeforeEach
    void setUp() {
        service = new WorkspaceService(
                rowMapper, metaMapper, objectMapper, projectAccess, properties, auditService);
        WorkspaceMetaEntity meta = new WorkspaceMetaEntity();
        meta.setProjectId(PROJECT);
        meta.setVersion(5L);
        when(metaMapper.lockForProject(PROJECT)).thenReturn(meta);
    }

    private static WorkspaceRowDtos.SyncRequest upload(long updatedAt, String name) {
        return new WorkspaceRowDtos.SyncRequest(
                List.of(),
                List.of(new WorkspaceRowDtos.RequestRow(
                        "r1", updatedAt, false, "c1", "", name, "GET",
                        "http://example", "http", 0, Map.of())),
                List.of(), List.of(), List.of(), List.of(), List.of(), null);
    }

    /** A stored row with exactly the same business content as {@link #upload}. */
    private static WorkspaceRowEntity stored(long updatedAt, String name) {
        WorkspaceRowEntity row = new WorkspaceRowEntity();
        row.setId("r1");
        row.setProjectId(PROJECT);
        row.setKind("request");
        row.setParentId("c1");
        row.setFolderPath("");
        row.setName(name);
        row.setMethod("GET");
        row.setUrl("http://example");
        row.setProtocol("http");
        row.setPosition(0);
        row.setEnabled(true);
        row.setUpdatedAt(updatedAt);
        row.setRowVersion(5L);
        row.setTombstone(false);
        row.setData("{}");
        return row;
    }

    private WorkspaceRowDtos.AckResponse sync(long updatedAt, String name) {
        try (MockedStatic<CurrentUser> current = mockStatic(CurrentUser.class)) {
            current.when(CurrentUser::requireId).thenReturn(42L);
            return service.syncAck(PROJECT, upload(updatedAt, name));
        }
    }

    @Test
    void staleRejectedRowIsRestampedSoTheNextDeltaPullContainsTheServerWinner() {
        when(rowMapper.selectById("r1")).thenReturn(stored(20L, "ServerWinner"));

        WorkspaceRowDtos.AckResponse ack = sync(15L, "LocalStaleEdit");
        assertFalse(ack.accepted().get(0).applied(), "服务端必须拒绝陈旧行");

        ArgumentCaptor<WorkspaceRowEntity> marker = ArgumentCaptor.forClass(WorkspaceRowEntity.class);
        verify(rowMapper).updateById(marker.capture());
        assertEquals("r1", marker.getValue().getId());
        assertEquals(6L, marker.getValue().getRowVersion(),
                "被拒绝的权威行必须盖本次同步的版本，否则增量游标永远看不到它");
        verify(rowMapper, never()).insert(any(WorkspaceRowEntity.class));
    }

    @Test
    void idempotentSameContentResendKeepsRowVersionStable() {
        when(rowMapper.selectById("r1")).thenReturn(stored(20L, "ServerWinner"));

        WorkspaceRowDtos.AckResponse ack = sync(20L, "ServerWinner");
        assertFalse(ack.accepted().get(0).applied());

        verify(rowMapper, never()).updateById(any(WorkspaceRowEntity.class));
        verify(rowMapper, never()).insert(any(WorkspaceRowEntity.class));
    }

    private static WorkspaceRowDtos.SyncRequest positionUpload(
            long at, String domain, int position) {
        return new WorkspaceRowDtos.SyncRequest(
                List.of(), List.of(), List.of(), List.of(), List.of(), List.of(), List.of(), null,
                new WorkspaceRowDtos.PositionPatch(
                        at, Map.of(domain, List.of(List.<Object>of("r1", position)))));
    }

    private WorkspaceRowDtos.AckResponse syncPosition(WorkspaceRowDtos.SyncRequest request) {
        try (MockedStatic<CurrentUser> current = mockStatic(CurrentUser.class)) {
            current.when(CurrentUser::requireId).thenReturn(42L);
            return service.syncAck(PROJECT, request);
        }
    }

    @Test
    void positionPatchUpdatesOnlyPositionTimestampAndCursor() {
        when(rowMapper.selectById("r1")).thenReturn(stored(20L, "ServerWinner"));

        WorkspaceRowDtos.AckResponse ack = syncPosition(positionUpload(30L, "requests", 7));
        assertTrue(ack.accepted().get(0).applied());

        ArgumentCaptor<WorkspaceRowEntity> patch = ArgumentCaptor.forClass(WorkspaceRowEntity.class);
        verify(rowMapper).updateById(patch.capture());
        assertEquals("r1", patch.getValue().getId());
        assertEquals(7, patch.getValue().getPosition());
        assertEquals(30L, patch.getValue().getUpdatedAt());
        assertEquals(6L, patch.getValue().getRowVersion());
        assertNull(patch.getValue().getName(), "位置补丁不能覆盖行内容");
        assertNull(patch.getValue().getData(), "位置补丁不能覆盖行内容");
        verify(rowMapper, never()).insert(any(WorkspaceRowEntity.class));
    }

    @Test
    void stalePositionPatchIsRejectedAndRestampedForDeltaCursor() {
        when(rowMapper.selectById("r1")).thenReturn(stored(20L, "ServerWinner"));

        WorkspaceRowDtos.AckResponse ack = syncPosition(positionUpload(10L, "requests", 7));
        assertFalse(ack.accepted().get(0).applied());

        ArgumentCaptor<WorkspaceRowEntity> marker = ArgumentCaptor.forClass(WorkspaceRowEntity.class);
        verify(rowMapper).updateById(marker.capture());
        assertEquals(6L, marker.getValue().getRowVersion());
        assertNull(marker.getValue().getPosition(), "被拒绝的补丁不能改动权威行内容");
        assertNull(marker.getValue().getUpdatedAt());
    }

    @Test
    void positionPatchRejectsUnknownDomain() {
        assertThrows(BizException.class,
                () -> syncPosition(positionUpload(30L, "cases", 7)));
    }

    @Test
    void positionPatchRejectsMalformedTuplesAndNegativeTimestamps() {
        WorkspaceRowDtos.SyncRequest malformedTuple = new WorkspaceRowDtos.SyncRequest(
                List.of(), List.of(), List.of(), List.of(), List.of(), List.of(), List.of(), null,
                new WorkspaceRowDtos.PositionPatch(
                        30L, Map.of("requests", List.of(List.<Object>of("r1")))));
        assertThrows(BizException.class, () -> syncPosition(malformedTuple));

        WorkspaceRowDtos.SyncRequest negativeAt = new WorkspaceRowDtos.SyncRequest(
                List.of(), List.of(), List.of(), List.of(), List.of(), List.of(), List.of(), null,
                new WorkspaceRowDtos.PositionPatch(
                        -1L, Map.of("requests", List.of(List.<Object>of("r1", 7)))));
        assertThrows(BizException.class, () -> syncPosition(negativeAt));
    }
}
